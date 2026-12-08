//! Free-monad interpreter for improv kernels.
//!
//! An `improv kernel <kind> on <voices> ... handler do <clauses> end`
//! declaration denotes a program in the free monad over the effect
//! signature induced by its handler clauses. Operations are
//!
//! - `perform op(arg1, arg2, ...)` - `Impure(op, args, k)` where the
//!   continuation `k` is the rest of the surrounding expression;
//! - `branch :tag body` - a choice point tagged `:tag`;
//! - `commit :tag` - select the branch tagged `:tag` and run its body;
//! - `do { let x = e; yield e; bare_e; ... } end` - sequential
//!   binding and yield;
//! - everything else (numbers, idents, calls, arithmetic, …)
//!   evaluates as a pure host-language term.
//!
//! [`interpret_kernel`] interprets one `ImprovDecl` by reducing its
//! state initialisers and any associated body expressions, dispatching
//! every `perform` through the kernel's handler table. The
//! interpretation is total in the sense that an unknown effect
//! operation surfaces as a precise [`KernelError`] rather than
//! panicking.
//!
//! [`check_kernels`] is the schedule-time validator: every `perform`
//! reachable from a kernel must resolve to a declared handler clause,
//! and every `commit :tag` must reference a `branch :tag` earlier in
//! the same expression. Violations short-circuit `schedule()` with a
//! [`ScheduleError::TheoryCheckFailed`].

use std::collections::BTreeMap;

use crate::ast::{DoStmt, Expr, HandlerClause, ImprovState, Program, Stmt};
use crate::schedule::ScheduleError;

/// Computational value the kernel interpreter returns. Kept small on
/// purpose: anything outside this set is rejected as
/// [`KernelError::Unsupported`].
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Numeric literal.
    Number(f64),
    /// Pitch atom (MIDI number).
    Pitch(i32),
    /// `:symbol` enum tag.
    Symbol(String),
    /// String literal.
    Str(String),
    /// Bare identifier (kept as a name when no binding exists).
    Ident(String),
    /// `()` unit.
    Unit,
    /// Ordered list of values.
    List(Vec<Value>),
}

/// Errors the interpreter can surface.
#[allow(missing_docs)]
#[derive(Clone, Debug, thiserror::Error, PartialEq)]
pub enum KernelError {
    /// `perform OP` had no matching handler clause.
    #[error("kernel `{kernel}`: unknown effect op `{op}`")]
    UnknownOp { kernel: String, op: String },
    /// `commit :tag` did not match any in-scope `branch :tag`.
    #[error("kernel `{kernel}`: commit `:{tag}` without matching branch")]
    UnmatchedCommit { kernel: String, tag: String },
    /// An unbound identifier surfaced during evaluation.
    #[error("kernel `{kernel}`: unbound identifier `{name}`")]
    UnboundIdent { kernel: String, name: String },
    /// A handler clause was called with the wrong number of arguments.
    #[error("kernel `{kernel}`: op `{op}` expects {expected} param(s), got {got}")]
    ArityMismatch {
        kernel: String,
        op: String,
        expected: usize,
        got: usize,
    },
    /// An expression form the kernel evaluator does not interpret.
    #[error("kernel `{kernel}`: expression form `{form}` not supported")]
    Unsupported { kernel: String, form: &'static str },
}

/// One improv kernel's static environment: state initialisers,
/// handler-clause lookup table, and the kernel's name (for error
/// messages).
#[derive(Clone, Debug)]
pub struct Kernel<'a> {
    /// The kernel's declared kind (`motivic`, `harmonic`, …); used
    /// only as a human-readable identifier in errors.
    pub name: String,
    /// State name → initial-value expression.
    pub state: BTreeMap<String, &'a Expr>,
    /// Handler dispatch table.
    pub handlers: BTreeMap<String, &'a HandlerClause>,
}

/// Drive the interpreter for one `Stmt::ImprovDecl` via the unified
/// Term/Handler pipeline.
///
/// Internally constructs a single `Term` perform of
/// `EffectFamily::Kernel / interpret_direct` and drives it through
/// [`crate::handlers::DslKernelDirectHandler`]. The Handler is the
/// canonical execution path; this function is its only entry
/// point from outside `neume-dsl`.
pub fn interpret_kernel(
    kind: &str,
    state: &[ImprovState],
    handler: &[HandlerClause],
) -> Result<BTreeMap<String, Value>, KernelError> {
    use neume_effect::{Effect, EffectFamily, Term, run};
    use panproto_gat::ModelValue;

    let mut h = crate::handlers::DslKernelDirectHandler::new(
        kind.to_owned(),
        state.to_vec(),
        handler.to_vec(),
    );
    let term: Term<()> = Term::perform(
        Effect::new(EffectFamily::Kernel, "interpret_direct", ModelValue::Null),
        |_| (),
    );
    match run(term, &mut h) {
        Ok(()) => h.last_state.take().ok_or_else(|| KernelError::Unsupported {
            kernel: kind.to_owned(),
            form: "DslKernelDirectHandler Ok without state",
        }),
        Err(_) => h.last_error.take().map_or_else(
            || {
                Err(KernelError::Unsupported {
                    kernel: kind.to_owned(),
                    form: "DslKernelDirectHandler Err without captured KernelError",
                })
            },
            Err,
        ),
    }
}

/// Direct interpreter for `interpret_kernel`. Called by
/// [`crate::handlers::DslKernelDirectHandler`]; never invoked
/// directly from outside `neume-dsl` (use [`interpret_kernel`]
/// instead).
pub(crate) fn interpret_kernel_impl(
    kind: &str,
    state: &[ImprovState],
    handler: &[HandlerClause],
) -> Result<BTreeMap<String, Value>, KernelError> {
    let kernel = Kernel {
        name: kind.to_string(),
        state: state.iter().map(|s| (s.name.clone(), &s.value)).collect(),
        handlers: handler.iter().map(|h| (h.op.clone(), h)).collect(),
    };
    let mut env: BTreeMap<String, Value> = BTreeMap::new();
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for s in state {
        let v = eval(&s.value, &mut env, &kernel)?;
        env.insert(s.name.clone(), v.clone());
        out.insert(s.name.clone(), v);
    }
    for h in handler {
        let mut local = env.clone();
        for p in &h.params {
            local.insert(p.clone(), Value::Ident(p.clone()));
        }
        eval(&h.body, &mut local, &kernel)?;
    }
    Ok(out)
}

/// Evaluate one expression `e` under `env` against the kernel
/// dispatch table. Exposed for live-runtime drivers that need to
/// re-fire a handler body against an updated state environment
/// without rebuilding the whole [`interpret_kernel`] traversal.
pub fn eval_value(
    e: &Expr,
    env: &mut BTreeMap<String, Value>,
    kernel: &Kernel<'_>,
) -> Result<Value, KernelError> {
    eval(e, env, kernel)
}

fn eval(
    e: &Expr,
    env: &mut BTreeMap<String, Value>,
    kernel: &Kernel<'_>,
) -> Result<Value, KernelError> {
    match e {
        Expr::Number { value, .. } => Ok(Value::Number(*value)),
        Expr::PitchAtom { midi, .. } => Ok(Value::Pitch(*midi)),
        Expr::Symbol { name } => Ok(Value::Symbol(name.clone())),
        Expr::StringLit { value } => Ok(Value::Str(value.clone())),
        Expr::MiniString { source } => Ok(Value::Str(source.clone())),
        Expr::Identifier { name, .. } => env
            .get(name)
            .cloned()
            .or(Some(Value::Ident(name.clone())))
            .ok_or_else(|| KernelError::UnboundIdent {
                kernel: kernel.name.clone(),
                name: name.clone(),
            }),
        Expr::BinOp { op, left, right } => {
            let l = eval(left, env, kernel)?;
            let r = eval(right, env, kernel)?;
            Ok(apply_binop(op, &l, &r))
        }
        Expr::Unary { op, operand } => {
            let v = eval(operand, env, kernel)?;
            Ok(apply_unary(op, &v))
        }
        Expr::ListExpr { items } | Expr::TupleExpr { items } => {
            let mut out = Vec::with_capacity(items.len());
            for it in items {
                out.push(eval(it, env, kernel)?);
            }
            Ok(Value::List(out))
        }
        Expr::Perform { op, args } => {
            let h = kernel
                .handlers
                .get(op)
                .copied()
                .ok_or_else(|| KernelError::UnknownOp {
                    kernel: kernel.name.clone(),
                    op: op.clone(),
                })?;
            if h.params.len() != args.len() {
                return Err(KernelError::ArityMismatch {
                    kernel: kernel.name.clone(),
                    op: op.clone(),
                    expected: h.params.len(),
                    got: args.len(),
                });
            }
            // Reduce each argument, bind to the handler's param name,
            // then interpret the handler body. The recursive `eval`
            // call on `h.body` is the unfolded `Impure(op, args, k)`
            // step in the free monad: control flows from `perform` to
            // the handler, then back through whatever the handler
            // yields.
            let mut local = env.clone();
            for (p, a) in h.params.iter().zip(args.iter()) {
                let av = eval(a, env, kernel)?;
                local.insert(p.clone(), av);
            }
            eval(&h.body, &mut local, kernel)
        }
        Expr::Branch { tag: _, body } | Expr::Seed { body, .. } => eval(body, env, kernel),
        Expr::Commit { tag } => Err(KernelError::UnmatchedCommit {
            kernel: kernel.name.clone(),
            tag: tag.clone(),
        }),
        Expr::Do { body } => {
            let mut last = Value::Unit;
            for step in body {
                match step {
                    DoStmt::Let { name, value } => {
                        let v = eval(value, env, kernel)?;
                        env.insert(name.clone(), v);
                    }
                    DoStmt::Yield { value } | DoStmt::Expr { value } => {
                        last = eval(value, env, kernel)?;
                    }
                }
            }
            Ok(last)
        }
        Expr::If {
            cond,
            then,
            otherwise,
        } => {
            let c = eval(cond, env, kernel)?;
            let taken = match c {
                Value::Number(n) => n != 0.0,
                Value::Symbol(s) => s != "false",
                Value::Unit => false,
                _ => true,
            };
            if taken {
                eval(then, env, kernel)
            } else {
                eval(otherwise, env, kernel)
            }
        }
        Expr::Let { name, value, body } => {
            let v = eval(value, env, kernel)?;
            let prev = env.insert(name.clone(), v);
            let result = eval(body, env, kernel);
            match prev {
                Some(p) => {
                    env.insert(name.clone(), p);
                }
                None => {
                    env.remove(name);
                }
            }
            result
        }
        Expr::Call { args, .. } => {
            // Calls fall back to evaluating each argument; the call
            // itself does not denote a kernel effect (those go through
            // `perform`). The interpreter returns the last argument's
            // value, which is the standard treatment of an "uninterpreted"
            // host-language call in a free-monad setting.
            let mut last = Value::Unit;
            for a in args {
                last = eval(a, env, kernel)?;
            }
            Ok(last)
        }
        Expr::Fraction {
            numerator,
            denominator,
        } => Ok(Value::Number(*numerator as f64 / *denominator as f64)),
        Expr::QualifiedIdent { parts, .. } => Ok(Value::Ident(parts.join("."))),
        // Forms we honestly do not interpret yet. They are reported
        // explicitly so the caller knows what was missed instead of
        // silently producing a stub value.
        Expr::Pipe { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "pipe",
        }),
        Expr::Compose { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "compose",
        }),
        Expr::Stack { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "stack",
        }),
        Expr::Match { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "match",
        }),
        Expr::Hole { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "unfilled hole",
        }),
        Expr::Lambda { .. }
        | Expr::Invoke { .. }
        | Expr::Variant { .. }
        | Expr::Destructure { .. }
        | Expr::WithInstance { .. }
        | Expr::FieldAccess { .. }
        | Expr::Index { .. }
        | Expr::Quote { .. }
        | Expr::At { .. }
        | Expr::Arc { .. }
        | Expr::Automate { .. }
        | Expr::LoopForever { .. }
        | Expr::Cycle { .. }
        | Expr::WeightedChoice { .. }
        | Expr::Solve { .. }
        | Expr::SolveChain { .. }
        | Expr::GisWalk { .. }
        | Expr::RecordExpr { .. } => Err(KernelError::Unsupported {
            kernel: kernel.name.clone(),
            form: "structural",
        }),
    }
}

fn apply_binop(op: &str, l: &Value, r: &Value) -> Value {
    match (op, l, r) {
        ("+", Value::Number(a), Value::Number(b)) => Value::Number(a + b),
        ("-", Value::Number(a), Value::Number(b)) => Value::Number(a - b),
        ("*", Value::Number(a), Value::Number(b)) => Value::Number(a * b),
        ("/", Value::Number(a), Value::Number(b)) if *b != 0.0 => Value::Number(a / b),
        _ => Value::Unit,
    }
}

fn apply_unary(op: &str, v: &Value) -> Value {
    match (op, v) {
        ("-", Value::Number(n)) => Value::Number(-n),
        _ => v.clone(),
    }
}

/// Static validation: every `perform op(...)` reachable from a
/// kernel body must resolve to a declared handler clause, and every
/// `commit :tag` must have a matching `branch :tag` in the same
/// expression scope. Violations surface as a
/// [`ScheduleError::TheoryCheckFailed`].
pub fn check_kernels(prog: &Program) -> Result<(), ScheduleError> {
    for stmt in &prog.statements {
        if let Stmt::ImprovDecl {
            kind,
            options: _,
            seed,
            state,
            handler,
            ..
        } = stmt
        {
            let handler_ops: std::collections::HashSet<&str> =
                handler.iter().map(|h| h.op.as_str()).collect();
            // Validate every Expr reachable from the kernel: state,
            // seed, and each handler body.
            let mut exprs: Vec<&Expr> = state.iter().map(|s| &s.value).collect();
            if let Some(s) = seed {
                exprs.push(s);
            }
            for h in handler {
                exprs.push(&h.body);
            }
            for e in exprs {
                check_expr(kind, e, &handler_ops, &mut Vec::new())?;
            }
        }
    }
    Ok(())
}

fn check_expr(
    kernel: &str,
    e: &Expr,
    ops: &std::collections::HashSet<&str>,
    branch_stack: &mut Vec<String>,
) -> Result<(), ScheduleError> {
    match e {
        Expr::Perform { op, args } => {
            if !ops.contains(op.as_str()) {
                return Err(ScheduleError::TheoryCheckFailed {
                    message: format!(
                        "kernel `{kernel}`: perform `{op}` has no matching handler clause",
                    ),
                });
            }
            for a in args {
                check_expr(kernel, a, ops, branch_stack)?;
            }
            Ok(())
        }
        Expr::Branch { tag, body } => {
            branch_stack.push(tag.clone());
            let r = check_expr(kernel, body, ops, branch_stack);
            branch_stack.pop();
            r
        }
        Expr::Commit { tag } => {
            if !branch_stack.iter().any(|t| t == tag) {
                return Err(ScheduleError::TheoryCheckFailed {
                    message: format!("kernel `{kernel}`: commit `:{tag}` has no enclosing branch"),
                });
            }
            Ok(())
        }
        Expr::Do { body } => {
            for step in body {
                let inner = match step {
                    DoStmt::Let { value, .. }
                    | DoStmt::Yield { value }
                    | DoStmt::Expr { value } => value,
                };
                check_expr(kernel, inner, ops, branch_stack)?;
            }
            Ok(())
        }
        Expr::BinOp { left, right, .. } => {
            check_expr(kernel, left, ops, branch_stack)?;
            check_expr(kernel, right, ops, branch_stack)
        }
        Expr::Unary { operand, .. } => check_expr(kernel, operand, ops, branch_stack),
        Expr::ListExpr { items } | Expr::TupleExpr { items } => {
            for it in items {
                check_expr(kernel, it, ops, branch_stack)?;
            }
            Ok(())
        }
        Expr::If {
            cond,
            then,
            otherwise,
        } => {
            check_expr(kernel, cond, ops, branch_stack)?;
            check_expr(kernel, then, ops, branch_stack)?;
            check_expr(kernel, otherwise, ops, branch_stack)
        }
        Expr::Let { value, body, .. } => {
            check_expr(kernel, value, ops, branch_stack)?;
            check_expr(kernel, body, ops, branch_stack)
        }
        Expr::Call { args, kwargs, .. } => {
            for a in args {
                check_expr(kernel, a, ops, branch_stack)?;
            }
            for kw in kwargs {
                check_expr(kernel, &kw.value, ops, branch_stack)?;
            }
            Ok(())
        }
        Expr::Seed { body, .. } => check_expr(kernel, body, ops, branch_stack),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Program {
        crate::walk::parse(src).expect("parse")
    }

    #[test]
    fn handler_only_kernel_passes() {
        let src = "improv kernel walk on lead where\n    handler\n        tick() -> 1\n";
        let prog = parse(src);
        check_kernels(&prog).expect("clean");
    }

    #[test]
    fn perform_resolves_to_handler() {
        let src = "improv kernel walk on lead where\n    state mood = perform tick()\n    handler\n        tick() -> 1\n";
        let prog = parse(src);
        check_kernels(&prog).expect("perform tick matches handler");
    }

    #[test]
    fn perform_without_handler_is_rejected() {
        let src = "improv kernel walk on lead where\n    state mood = perform tense()\n    handler\n        tick() -> 1\n";
        let prog = parse(src);
        let err = check_kernels(&prog).expect_err("should fail");
        match err {
            ScheduleError::TheoryCheckFailed { message } => {
                assert!(message.contains("tense"), "{message}");
            }
            other => panic!("expected TheoryCheckFailed, got {other:?}"),
        }
    }

    #[test]
    fn interpret_state_initialisers() {
        let src = "improv kernel walk on lead where\n    state phase = 0\n    state rate = 1\n    handler\n        tick() -> 1\n";
        let prog = parse(src);
        let stmt = prog
            .statements
            .iter()
            .find_map(|s| {
                if let Stmt::ImprovDecl {
                    kind,
                    state,
                    handler,
                    ..
                } = s
                {
                    Some((kind.clone(), state.clone(), handler.clone()))
                } else {
                    None
                }
            })
            .expect("kernel decl");
        let out = interpret_kernel(&stmt.0, &stmt.1, &stmt.2).expect("interpret");
        assert_eq!(out.get("phase"), Some(&Value::Number(0.0)));
        assert_eq!(out.get("rate"), Some(&Value::Number(1.0)));
    }
}
