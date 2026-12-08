//! Macro expander: a pre-evaluation pass that substitutes
//! `macro name(p1, p2, ...) = body` declarations into call sites.
//!
//! Macros are *expression-typed*: a `macro fifth(x) = x |> transpose(7)`
//! declaration registers `fifth` as a rewrite rule. The expander then
//! walks the program, looking for `Expr::Call { func: "fifth", args:
//! [arg1] }` and replacing each occurrence with the macro body with
//! `x` substituted by `arg1`.
//!
//! The substitution is hygienic with respect to `let`-bound names
//! inside the macro body: a body that contains `let y = ...` does not
//! capture an `y` in the surrounding scope, because every `Expr::Let
//! { name, ... }` shadows free occurrences of `name` in its `body`
//! before substitution descends. Macro recursion is bounded by a
//! depth limit so a self-referential macro surfaces a precise error
//! rather than diverging.
//!
//! [`expand_macros`] is the entry point: it is intended to run *before*
//! [`crate::schedule()`]. After expansion every macro call has been
//! replaced; the schedule layer never has to know macros exist.

use std::collections::BTreeMap;

use crate::ast::{DoStmt, Expr, KwArg, MacroBody, MatchCase, MatchPattern, Program, Stmt};
use crate::schedule::ScheduleError;

/// Hard cap on recursive macro expansion. Bumps from a self-
/// referential `macro f(x) = f(x)` surface a clean error long before
/// the call stack overflows.
const MAX_DEPTH: usize = 64;

/// Walk `prog` and rewrite every macro call to the macro's body with
/// arguments substituted. Returns the rewritten program. Unknown
/// identifiers in a call's `func` position are left alone (they may
/// be built-in pattern functions like `mini`, `random`, …).
pub fn expand_macros(prog: &Program) -> Result<Program, ScheduleError> {
    let mut macros: BTreeMap<String, MacroDef> = BTreeMap::new();
    for s in &prog.statements {
        if let Stmt::MacroDecl {
            name,
            params,
            body: MacroBody::Expr { body },
            ..
        } = s
        {
            macros.insert(
                name.clone(),
                MacroDef {
                    params: params.iter().map(|p| p.name.clone()).collect(),
                    body: body.clone(),
                },
            );
        }
    }
    let mut out_stmts = Vec::with_capacity(prog.statements.len());
    for s in &prog.statements {
        if matches!(s, Stmt::MacroDecl { .. }) {
            continue;
        }
        out_stmts.push(expand_stmt(s, &macros, 0)?);
    }
    Ok(Program {
        statements: out_stmts,
    })
}

struct MacroDef {
    params: Vec<String>,
    body: Expr,
}

fn expand_stmt(
    s: &Stmt,
    macros: &BTreeMap<String, MacroDef>,
    depth: usize,
) -> Result<Stmt, ScheduleError> {
    if depth > MAX_DEPTH {
        return Err(ScheduleError::UnknownFunction {
            name: format!("macro expansion exceeded depth {MAX_DEPTH}"),
            span: Some(s.span()),
        });
    }
    Ok(match s {
        Stmt::LetDecl { name, value, span } => Stmt::LetDecl {
            name: name.clone(),
            value: expand_expr(value, macros, depth)?,
            span: *span,
        },
        Stmt::VoiceDecl {
            name,
            bus,
            body,
            span,
        } => Stmt::VoiceDecl {
            name: name.clone(),
            bus: bus.clone(),
            body: expand_expr(body, macros, depth)?,
            span: *span,
        },
        Stmt::OnCueDecl { name, body, span } => Stmt::OnCueDecl {
            name: name.clone(),
            body: expand_expr(body, macros, depth)?,
            span: *span,
        },
        Stmt::CueDecl {
            name,
            trigger,
            span,
        } => Stmt::CueDecl {
            name: name.clone(),
            trigger: expand_expr(trigger, macros, depth)?,
            span: *span,
        },
        other => other.clone(),
    })
}

fn expand_expr(
    e: &Expr,
    macros: &BTreeMap<String, MacroDef>,
    depth: usize,
) -> Result<Expr, ScheduleError> {
    if depth > MAX_DEPTH {
        return Err(ScheduleError::UnknownFunction {
            name: format!("macro expansion exceeded depth {MAX_DEPTH}"),
            span: e.span(),
        });
    }
    Ok(match e {
        Expr::Lambda { span, params, body } => Expr::Lambda {
            span: *span,
            params: params.clone(),
            body: Box::new(expand_expr(body, macros, depth + 1)?),
        },
        Expr::Invoke { span, callee, args } => Expr::Invoke {
            span: *span,
            callee: Box::new(expand_expr(callee, macros, depth + 1)?),
            args: args
                .iter()
                .map(|arg| expand_expr(arg, macros, depth + 1))
                .collect::<Result<_, _>>()?,
        },
        Expr::Variant {
            span,
            label,
            payload,
        } => Expr::Variant {
            span: *span,
            label: label.clone(),
            payload: payload
                .as_ref()
                .map(|arg| expand_expr(arg, macros, depth + 1).map(Box::new))
                .transpose()?,
        },
        Expr::Destructure {
            span,
            pat,
            value,
            body,
        } => Expr::Destructure {
            span: *span,
            pat: pat.clone(),
            value: Box::new(expand_expr(value, macros, depth + 1)?),
            body: Box::new(expand_expr(body, macros, depth + 1)?),
        },
        Expr::WithInstance {
            span,
            name,
            interface,
            body,
        } => Expr::WithInstance {
            span: *span,
            name: name.clone(),
            interface: interface.clone(),
            body: Box::new(expand_expr(body, macros, depth + 1)?),
        },
        Expr::Call {
            func,
            args,
            kwargs,
            span,
        } => {
            let expanded_args = args
                .iter()
                .map(|a| expand_expr(a, macros, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            let expanded_kwargs = kwargs
                .iter()
                .map(|kw| {
                    Ok(KwArg {
                        key: kw.key.clone(),
                        value: expand_expr(&kw.value, macros, depth + 1)?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let Some(def) = macros.get(func) {
                if def.params.len() != expanded_args.len() {
                    return Err(ScheduleError::BadArg {
                        func: func.clone(),
                        expected: "macro arity mismatch",
                        got: format!(
                            "{} args, expected {}",
                            expanded_args.len(),
                            def.params.len()
                        ),
                    });
                }
                let mut bindings: BTreeMap<String, Expr> = BTreeMap::new();
                for (p, a) in def.params.iter().zip(expanded_args.iter()) {
                    bindings.insert(p.clone(), a.clone());
                }
                // Substitute, then recursively re-expand so nested
                // macro calls in the body get resolved.
                let substituted = substitute(&def.body, &bindings);
                return expand_expr(&substituted, macros, depth + 1);
            }
            Expr::Call {
                func: func.clone(),
                args: expanded_args,
                kwargs: expanded_kwargs,
                span: *span,
            }
        }
        Expr::BinOp { op, left, right } => Expr::BinOp {
            op: op.clone(),
            left: Box::new(expand_expr(left, macros, depth + 1)?),
            right: Box::new(expand_expr(right, macros, depth + 1)?),
        },
        Expr::Unary { op, operand } => Expr::Unary {
            op: op.clone(),
            operand: Box::new(expand_expr(operand, macros, depth + 1)?),
        },
        Expr::Pipe { left, right, span } => Expr::Pipe {
            left: Box::new(expand_expr(left, macros, depth + 1)?),
            right: Box::new(expand_expr(right, macros, depth + 1)?),
            span: *span,
        },
        Expr::Compose { left, right } => Expr::Compose {
            left: Box::new(expand_expr(left, macros, depth + 1)?),
            right: Box::new(expand_expr(right, macros, depth + 1)?),
        },
        Expr::Stack { left, right } => Expr::Stack {
            left: Box::new(expand_expr(left, macros, depth + 1)?),
            right: Box::new(expand_expr(right, macros, depth + 1)?),
        },
        Expr::ListExpr { items } => Expr::ListExpr {
            items: items
                .iter()
                .map(|i| expand_expr(i, macros, depth + 1))
                .collect::<Result<Vec<_>, _>>()?,
        },
        Expr::TupleExpr { items } => Expr::TupleExpr {
            items: items
                .iter()
                .map(|i| expand_expr(i, macros, depth + 1))
                .collect::<Result<Vec<_>, _>>()?,
        },
        Expr::WeightedChoice { span, label, items } => Expr::WeightedChoice {
            span: *span,
            label: label.clone(),
            items: items
                .iter()
                .map(|i| expand_expr(i, macros, depth + 1))
                .collect::<Result<Vec<_>, _>>()?,
        },
        Expr::Seed { label, body } => Expr::Seed {
            label: label.clone(),
            body: Box::new(expand_expr(body, macros, depth + 1)?),
        },
        Expr::If {
            cond,
            then,
            otherwise,
        } => Expr::If {
            cond: Box::new(expand_expr(cond, macros, depth + 1)?),
            then: Box::new(expand_expr(then, macros, depth + 1)?),
            otherwise: Box::new(expand_expr(otherwise, macros, depth + 1)?),
        },
        Expr::Let { name, value, body } => Expr::Let {
            name: name.clone(),
            value: Box::new(expand_expr(value, macros, depth + 1)?),
            body: Box::new(expand_expr(body, macros, depth + 1)?),
        },
        Expr::Match { scrutinee, cases } => Expr::Match {
            scrutinee: Box::new(expand_expr(scrutinee, macros, depth + 1)?),
            cases: cases
                .iter()
                .map(|case| {
                    Ok(MatchCase {
                        pat: case.pat.clone(),
                        guard: case
                            .guard
                            .as_ref()
                            .map(|guard| expand_expr(guard, macros, depth + 1))
                            .transpose()?,
                        body: expand_expr(&case.body, macros, depth + 1)?,
                    })
                })
                .collect::<Result<_, ScheduleError>>()?,
        },
        Expr::Do { body } => Expr::Do {
            body: body
                .iter()
                .map(|step| {
                    Ok(match step {
                        DoStmt::Let { name, value } => DoStmt::Let {
                            name: name.clone(),
                            value: expand_expr(value, macros, depth + 1)?,
                        },
                        DoStmt::Yield { value } => DoStmt::Yield {
                            value: expand_expr(value, macros, depth + 1)?,
                        },
                        DoStmt::Expr { value } => DoStmt::Expr {
                            value: expand_expr(value, macros, depth + 1)?,
                        },
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
        },
        other => other.clone(),
    })
}

/// Substitute identifiers named in `bindings` with their bound
/// expressions. Hygiene: a `let name = ...` inner binding *shadows*
/// any outer binding with the same name, so substitution stops at
/// that shadow.
fn substitute(e: &Expr, bindings: &BTreeMap<String, Expr>) -> Expr {
    match e {
        Expr::Lambda { span, params, body } => {
            let mut scope = bindings.clone();
            for param in params {
                scope.remove(&param.name);
            }
            Expr::Lambda {
                span: *span,
                params: params.clone(),
                body: Box::new(substitute(body, &scope)),
            }
        }
        Expr::Invoke { span, callee, args } => Expr::Invoke {
            span: *span,
            callee: Box::new(substitute(callee, bindings)),
            args: args.iter().map(|arg| substitute(arg, bindings)).collect(),
        },
        Expr::Variant {
            span,
            label,
            payload,
        } => Expr::Variant {
            span: *span,
            label: label.clone(),
            payload: payload
                .as_ref()
                .map(|arg| Box::new(substitute(arg, bindings))),
        },
        Expr::Destructure {
            span,
            pat,
            value,
            body,
        } => {
            let mut scope = bindings.clone();
            remove_pattern_bindings(pat, &mut scope);
            Expr::Destructure {
                span: *span,
                pat: pat.clone(),
                value: Box::new(substitute(value, bindings)),
                body: Box::new(substitute(body, &scope)),
            }
        }
        Expr::WithInstance {
            span,
            name,
            interface,
            body,
        } => {
            let mut scope = bindings.clone();
            scope.remove(name);
            Expr::WithInstance {
                span: *span,
                name: name.clone(),
                interface: interface.clone(),
                body: Box::new(substitute(body, &scope)),
            }
        }
        Expr::Identifier { name, .. } => {
            if let Some(v) = bindings.get(name) {
                v.clone()
            } else {
                e.clone()
            }
        }
        Expr::BinOp { op, left, right } => Expr::BinOp {
            op: op.clone(),
            left: Box::new(substitute(left, bindings)),
            right: Box::new(substitute(right, bindings)),
        },
        Expr::Unary { op, operand } => Expr::Unary {
            op: op.clone(),
            operand: Box::new(substitute(operand, bindings)),
        },
        Expr::Call {
            func,
            args,
            kwargs,
            span,
        } => Expr::Call {
            func: func.clone(),
            args: args.iter().map(|a| substitute(a, bindings)).collect(),
            kwargs: kwargs
                .iter()
                .map(|kw| KwArg {
                    key: kw.key.clone(),
                    value: substitute(&kw.value, bindings),
                })
                .collect(),
            span: *span,
        },
        Expr::Pipe { left, right, span } => Expr::Pipe {
            left: Box::new(substitute(left, bindings)),
            right: Box::new(substitute(right, bindings)),
            span: *span,
        },
        Expr::Compose { left, right } => Expr::Compose {
            left: Box::new(substitute(left, bindings)),
            right: Box::new(substitute(right, bindings)),
        },
        Expr::Stack { left, right } => Expr::Stack {
            left: Box::new(substitute(left, bindings)),
            right: Box::new(substitute(right, bindings)),
        },
        Expr::ListExpr { items } => Expr::ListExpr {
            items: items.iter().map(|i| substitute(i, bindings)).collect(),
        },
        Expr::TupleExpr { items } => Expr::TupleExpr {
            items: items.iter().map(|i| substitute(i, bindings)).collect(),
        },
        Expr::WeightedChoice { span, label, items } => Expr::WeightedChoice {
            span: *span,
            label: label.clone(),
            items: items.iter().map(|i| substitute(i, bindings)).collect(),
        },
        Expr::Seed { label, body } => Expr::Seed {
            label: label.clone(),
            body: Box::new(substitute(body, bindings)),
        },
        Expr::If {
            cond,
            then,
            otherwise,
        } => Expr::If {
            cond: Box::new(substitute(cond, bindings)),
            then: Box::new(substitute(then, bindings)),
            otherwise: Box::new(substitute(otherwise, bindings)),
        },
        Expr::Let { name, value, body } => {
            // Inner let shadows outer binding with the same name.
            let mut inner_bindings = bindings.clone();
            inner_bindings.remove(name);
            Expr::Let {
                name: name.clone(),
                value: Box::new(substitute(value, bindings)),
                body: Box::new(substitute(body, &inner_bindings)),
            }
        }
        Expr::Match { scrutinee, cases } => Expr::Match {
            scrutinee: Box::new(substitute(scrutinee, bindings)),
            cases: cases
                .iter()
                .map(|case| {
                    let mut scope = bindings.clone();
                    remove_pattern_bindings(&case.pat, &mut scope);
                    MatchCase {
                        pat: case.pat.clone(),
                        guard: case.guard.as_ref().map(|guard| substitute(guard, &scope)),
                        body: substitute(&case.body, &scope),
                    }
                })
                .collect(),
        },
        other => other.clone(),
    }
}

fn remove_pattern_bindings(pat: &MatchPattern, scope: &mut BTreeMap<String, Expr>) {
    match pat {
        MatchPattern::Identifier { name } => {
            scope.remove(name);
        }
        MatchPattern::Record { fields } => {
            for field in fields {
                remove_pattern_bindings(&field.pat, scope);
            }
        }
        MatchPattern::Tuple { items } => {
            for item in items {
                remove_pattern_bindings(item, scope);
            }
        }
        MatchPattern::Variant { payload, .. } => remove_pattern_bindings(payload, scope),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Stmt;

    fn parse(src: &str) -> Program {
        crate::walk::parse(src).expect("parse")
    }

    #[test]
    fn macro_call_substitutes_into_voice_body() {
        let src = "macro doubled(x) = x >> x\nvoice v on drums = doubled(\"60 62\")\n";
        let prog = parse(src);
        let expanded = expand_macros(&prog).expect("expand");
        // After expansion the program has no MacroDecl.
        assert!(
            !expanded
                .statements
                .iter()
                .any(|s| matches!(s, Stmt::MacroDecl { .. }))
        );
        // The voice body is now `"60 62" >> "60 62"`.
        let voice = expanded
            .statements
            .iter()
            .find(|s| matches!(s, Stmt::VoiceDecl { .. }))
            .expect("voice");
        if let Stmt::VoiceDecl { body, .. } = voice {
            assert!(matches!(body, Expr::Compose { .. }));
        }
    }

    #[test]
    fn recursive_macro_surfaces_error() {
        let src = "macro f(x) = f(x)\nvoice v on drums = f(\"60\")\n";
        let prog = parse(src);
        let err = expand_macros(&prog).expect_err("should explode");
        match err {
            ScheduleError::UnknownFunction { name, .. } => {
                assert!(name.contains("depth"), "{name}");
            }
            other => panic!("expected UnknownFunction, got {other:?}"),
        }
    }

    #[test]
    fn macro_arity_mismatch_is_rejected() {
        let src = "macro twin(x, y) = x >> y\nvoice v on drums = twin(\"60\")\n";
        let prog = parse(src);
        let err = expand_macros(&prog).expect_err("should fail");
        match err {
            ScheduleError::BadArg { func, .. } => assert_eq!(func, "twin"),
            other => panic!("expected BadArg, got {other:?}"),
        }
    }
}
