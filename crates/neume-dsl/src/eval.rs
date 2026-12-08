//! Expression evaluator for the parsed DSL.
//!
//! The evaluator is a *small-step interpreter* over [`Expr`] values:
//! given an `Env` of named bindings and a primitive registry, each
//! call to [`eval`] reduces one expression to a [`Value`]. The
//! supported operations cover the closed subset of the DSL's
//! expression surface that has a single canonical meaning:
//!
//! - numeric / string / symbol / pitch / fraction literals
//! - identifier and qualified-identifier lookup
//! - list, tuple, record-constructor literals
//! - binops `+ - * /` over numerics, `== != < <= > >=` over comparable
//!   values, `&&` over booleans
//! - unary `-` and `!`
//! - `if cond then a else b`
//! - `let x = e in body`
//! - `match e with | pat -> body | ...`
//! - `do` blocks with `let` and `yield` clauses
//! - `weighted_choice` (probabilistic draw, seedable)
//! - `cycle` and `loop forever` (lazy infinite-stream values)
//! - `perform op(args)` (effect operation; deferred to handler stack)
//! - `branch :tag body` / `commit :tag` (delimited control)
//! - `call` and `pipe` (function application)
//! - `at` and `quote` (zoom and transform application; held as opaque
//!   values, interpreted by downstream consumers)
//!
//! Expression forms whose semantics require runtime context (handler
//! stacks, mutable kernel state, schedule integration) yield a
//! [`Value::Effect`] sentinel; callers staging a schedule will lower
//! them via `neume_dsl::schedule` rather than this pure evaluator.

use std::collections::HashMap;
use std::sync::Arc;

use neume_stoch::{Mass, MassError, SeedPath};
use num_rational::Ratio;
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;

use crate::ast::{DoStmt, Expr, HandlerClause, KwArg, MatchCase, MatchPattern};
use crate::lifecycle::dispatch_hook_effect;
use crate::unparse::unparse_expr;

const TEMPER_BETA_SCALE: u64 = 1_000_000;
const WEIGHT_GRID: f64 = (1_u64 << 32) as f64;

/// Runtime value the evaluator produces.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Integer or float literal value.
    Number(f64),
    /// Boolean.
    Bool(bool),
    /// Quoted string (no surrounding quotes).
    Str(String),
    /// `:tag` symbol.
    Symbol(String),
    /// Pitch as a MIDI number.
    Pitch(i32),
    /// Mini-notation source (kept lazy; mini parser materialises it).
    Mini(String),
    /// A closed pattern or transform from the structural compiler.
    PreparedScore(Arc<Expr>),
    /// A tagged alternative with its optional payload.
    Variant {
        /// Tag without its leading colon.
        label: String,
        /// Payload when the alternative carries one.
        payload: Option<Box<Value>>,
    },
    /// `numerator/denominator` fraction kept exact.
    Fraction(i64, i64),
    /// Ordered list.
    List(Vec<Value>),
    /// Fixed-arity tuple.
    Tuple(Vec<Value>),
    /// Exact finite distribution over integral musical values.
    Dist(Mass<i64>),
    /// A harmonic-context predicate that the pure evaluator cannot decide.
    ///
    /// Schedule evaluation resolves this against a uniquely selected
    /// [`neume_core::HarmonicContext`].
    DeferredCondition {
        /// Distribution awaiting contextual filtering.
        dist: Mass<i64>,
        /// Predicate name, currently `in_field`.
        predicate: String,
    },
    /// Record (kept as field map; type is opaque at the value level).
    Record {
        /// Dotted record name as written.
        name: Vec<String>,
        /// Field assignments in source order.
        fields: Vec<(String, Value)>,
    },
    /// `lfo / env / cc / follow / lambda` modulation source.
    ModSource(Arc<Expr>),
    /// A coinductive stream: `cycle e` or `loop forever e`. The body
    /// expression is the seed; consumers (schedulers / transforms) drive
    /// the stream by re-evaluating the body.
    Stream {
        /// `true` for `loop forever`, `false` for `cycle`.
        forever: bool,
        /// Body expression.
        body: Arc<Expr>,
        /// Environment captured at construction time.
        env: Env,
    },
    /// `perform op(args)`. Materialised as an effect node so a
    /// handler stack can interpret it.
    Effect {
        /// Operation name.
        op: String,
        /// Evaluated argument values.
        args: Vec<Value>,
    },
    /// `branch :tag body` returns the body wrapped in a continuation
    /// marker; `commit :tag` produces a matching marker.
    Branch {
        /// Continuation tag.
        tag: String,
        /// Body of the branch.
        body: Box<Value>,
    },
    /// `commit :tag`.
    Commit {
        /// Commit tag.
        tag: String,
    },
    /// Result of `at` / `quote` / opaque calls. The unparsed source
    /// is kept so downstream layers can re-parse and process it.
    Opaque(String),
}

impl Value {
    /// Pull a numeric value, accepting `Number`, `Pitch`, and exact
    /// fractions.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Pitch(p) => Some(f64::from(*p)),
            Value::Fraction(num, den) if *den != 0 => Some((*num as f64) / (*den as f64)),
            _ => None,
        }
    }

    /// Pull a boolean. `Bool` matches; non-booleans never coerce
    /// implicitly so failures surface early.
    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Bool(b) = self {
            Some(*b)
        } else {
            None
        }
    }

    /// Pull a string (no implicit coercion).
    pub fn as_str(&self) -> Option<&str> {
        if let Value::Str(s) = self {
            Some(s.as_str())
        } else {
            None
        }
    }
}

/// Lexical environment threaded through evaluation.
///
/// Bindings live in persistent parent-linked frames. Cloning and
/// extending an environment are O(1); lookup is O(scope depth).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Env {
    frame: Option<Arc<EnvFrame>>,
}

#[derive(Debug, PartialEq)]
struct EnvFrame {
    bindings: HashMap<String, Value>,
    parent: Option<Arc<EnvFrame>>,
}

impl Env {
    /// Construct an empty environment.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Extend `self` with `name = value`; returns a new env sharing
    /// the original frame.
    #[must_use]
    pub fn bind(&self, name: &str, value: Value) -> Self {
        let bindings = HashMap::from([(name.to_owned(), value)]);
        Self {
            frame: Some(Arc::new(EnvFrame {
                bindings,
                parent: self.frame.clone(),
            })),
        }
    }

    /// Extend `self` with multiple bindings at once.
    #[must_use]
    pub fn bind_many<I, S>(&self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (S, Value)>,
        S: Into<String>,
    {
        let mut bindings = HashMap::new();
        for (k, v) in pairs {
            bindings.insert(k.into(), v);
        }
        Self {
            frame: Some(Arc::new(EnvFrame {
                bindings,
                parent: self.frame.clone(),
            })),
        }
    }

    /// Look up `name`; returns the bound value clone if any.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<Value> {
        let mut frame = self.frame.as_deref();
        while let Some(current) = frame {
            if let Some(value) = current.bindings.get(name) {
                return Some(value.clone());
            }
            frame = current.parent.as_deref();
        }
        None
    }
}

/// Errors raised during evaluation.
#[derive(Debug, thiserror::Error)]
pub enum EvalError {
    /// An unfinished score expression reached evaluation.
    #[error("fill ?{0} before preparing the score")]
    UnfilledHole(String),
    /// Identifier not in scope.
    #[error("unknown identifier `{0}`")]
    Unbound(String),
    /// Type-mismatched operand.
    #[error("{op} expected {expected}, got {got}")]
    TypeError {
        /// Operator / operation that rejected the value.
        op: String,
        /// What was expected.
        expected: String,
        /// What was actually seen, rendered via `unparse_expr`.
        got: String,
    },
    /// Division by zero, divisor was zero.
    #[error("division by zero")]
    DivByZero,
    /// `match` exhausted no arm.
    #[error("non-exhaustive match: no arm matched {scrutinee}")]
    NoMatch {
        /// The unmatched scrutinee.
        scrutinee: String,
    },
    /// `weighted_choice` over an empty list.
    #[error("weighted_choice over empty list")]
    EmptyChoice,
    /// `weighted_choice` weights summed to zero.
    #[error("weighted_choice weights sum to zero")]
    ZeroWeight,
    /// A finite-distribution operation failed.
    #[error("distribution operation `{op}` failed: {detail}")]
    Distribution {
        /// Distribution combinator being evaluated.
        op: String,
        /// Precise construction or arithmetic failure.
        detail: String,
    },
    /// Conditioning removed every supported value.
    #[error("condition by :{predicate} removed all distribution support")]
    EmptyCondition {
        /// Predicate named in the source.
        predicate: String,
    },
    /// A condition named no registered numeric predicate.
    #[error("unknown distribution predicate :{predicate}")]
    UnknownPredicate {
        /// Predicate named in the source.
        predicate: String,
    },
    /// A host rejected a lifecycle effect.
    #[error("perform {op}: {detail}")]
    LifecycleEffect {
        /// Invoked effect operation.
        op: String,
        /// Why this operation could not be staged.
        detail: String,
    },
    /// An unimplemented expression form was encountered.
    #[error("unsupported expression form: {form}")]
    Unsupported {
        /// Form tag (`pipe`, `field`, etc.).
        form: &'static str,
    },
}

/// A stack of handler frames used to interpret `perform` effects.
///
/// Each frame maps effect operation names to a `(params, body)`
/// closure capturing the source-level clause. When `perform op(args)`
/// fires, the evaluator walks the stack top-down: the first frame
/// that has a matching `op` runs its body with the params bound to
/// the evaluated arguments. If no frame matches, the result is the
/// usual `Value::Effect { op, args }` so callers can re-handle
/// further out.
#[derive(Clone, Debug, Default)]
pub struct HandlerStack {
    frames: Vec<HandlerFrame>,
    hook_notices: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
struct HandlerFrame {
    clauses: HashMap<String, (Vec<String>, Expr)>,
}

impl HandlerStack {
    /// Construct an empty handler stack.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn lifecycle() -> Self {
        Self {
            hook_notices: Some(Vec::new()),
            ..Self::default()
        }
    }

    pub(crate) fn into_hook_notices(self) -> Vec<String> {
        self.hook_notices.unwrap_or_default()
    }

    /// Push a frame built from a `Vec<HandlerClause>` (as emitted by
    /// the walker on an `improv ... handler` block).
    pub fn push(&mut self, clauses: &[HandlerClause]) {
        let mut frame = HandlerFrame {
            clauses: HashMap::new(),
        };
        for c in clauses {
            frame
                .clauses
                .insert(c.op.clone(), (c.params.clone(), c.body.clone()));
        }
        self.frames.push(frame);
    }

    /// Pop the top frame.
    pub fn pop(&mut self) {
        self.frames.pop();
    }

    fn dispatch(&self, op: &str) -> Option<(Vec<String>, Expr)> {
        for frame in self.frames.iter().rev() {
            if let Some(entry) = frame.clauses.get(op) {
                return Some(entry.clone());
            }
        }
        None
    }
}

/// Evaluate `expr` under `env`. Pure: takes no mutable state apart
/// from the rng for probabilistic operations.
pub fn eval(env: &Env, expr: &Expr) -> Result<Value, EvalError> {
    let mut rng = ChaCha8Rng::seed_from_u64(0x00C0_FFEE);
    let mut handlers = HandlerStack::new();
    eval_full(env, expr, &mut rng, &mut handlers)
}

/// Evaluate with a caller-supplied rng so `weighted_choice` and
/// other stochastic operations are reproducible.
pub fn eval_with(env: &Env, expr: &Expr, rng: &mut ChaCha8Rng) -> Result<Value, EvalError> {
    let mut handlers = HandlerStack::new();
    eval_full(env, expr, rng, &mut handlers)
}

/// Evaluate with both a caller-supplied rng and handler stack. When
/// `perform op(args)` fires and a matching handler is on the stack,
/// the handler's body runs with the params bound to the evaluated
/// arguments. Otherwise the result is `Value::Effect`.
pub fn eval_with_handlers(
    env: &Env,
    expr: &Expr,
    rng: &mut ChaCha8Rng,
    handlers: &mut HandlerStack,
) -> Result<Value, EvalError> {
    eval_full(env, expr, rng, handlers)
}

fn eval_full(
    env: &Env,
    expr: &Expr,
    rng: &mut ChaCha8Rng,
    handlers: &mut HandlerStack,
) -> Result<Value, EvalError> {
    if matches!(expr, Expr::FieldAccess { .. })
        && let Some(value) = selector_path(expr).and_then(|path| env.lookup(&path))
    {
        return Ok(value);
    }
    match expr {
        Expr::Lambda { .. } | Expr::Invoke { .. } => Err(EvalError::Unsupported {
            form: "function value outside a typed definition",
        }),
        Expr::Variant { label, payload, .. } => Ok(Value::Variant {
            label: label.clone(),
            payload: payload
                .as_ref()
                .map(|value| eval_full(env, value, rng, handlers).map(Box::new))
                .transpose()?,
        }),
        Expr::Destructure {
            pat, value, body, ..
        } => {
            let value = eval_full(env, value, rng, handlers)?;
            let scope = destructure(env, pat, &value)?;
            eval_full(&scope, body, rng, handlers)
        }
        Expr::Hole { name, .. } => Err(EvalError::UnfilledHole(name.clone())),
        Expr::Number { value, .. } => Ok(Value::Number(*value)),
        Expr::Fraction {
            numerator,
            denominator,
        } => Ok(Value::Fraction(*numerator, *denominator)),
        Expr::Symbol { name } => Ok(Value::Symbol(name.clone())),
        Expr::StringLit { value } => Ok(Value::Str(value.clone())),
        Expr::MiniString { source } => Ok(Value::Mini(source.clone())),
        Expr::Solve { .. } | Expr::SolveChain { .. } | Expr::GisWalk { .. } => {
            Err(EvalError::Unsupported { form: "solve" })
        }
        Expr::PitchAtom { midi, .. } => Ok(Value::Pitch(*midi)),
        Expr::Identifier { name, .. } => env
            .lookup(name)
            .ok_or_else(|| EvalError::Unbound(name.clone())),
        Expr::QualifiedIdent { parts, .. } => {
            let key = parts.join(".");
            env.lookup(&key).ok_or(EvalError::Unbound(key))
        }
        Expr::ListExpr { items } => {
            let vs = items
                .iter()
                .map(|e| eval_full(env, e, rng, handlers))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::List(vs))
        }
        Expr::TupleExpr { items } => {
            let vs = items
                .iter()
                .map(|e| eval_full(env, e, rng, handlers))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Tuple(vs))
        }
        Expr::RecordExpr { name, fields, .. } => {
            let evald = fields
                .iter()
                .map(|KwArg { key, value }| {
                    let v = eval_full(env, value, rng, handlers)?;
                    Ok((key.clone(), v))
                })
                .collect::<Result<Vec<_>, EvalError>>()?;
            Ok(Value::Record {
                name: name.clone(),
                fields: evald,
            })
        }
        Expr::Unary { op, operand } => {
            let v = eval_full(env, operand, rng, handlers)?;
            match op.as_str() {
                "-" => {
                    let n = v.as_number().ok_or_else(|| EvalError::TypeError {
                        op: "-".into(),
                        expected: "number".into(),
                        got: unparse_expr(operand),
                    })?;
                    Ok(Value::Number(-n))
                }
                "!" => {
                    let b = v.as_bool().ok_or_else(|| EvalError::TypeError {
                        op: "!".into(),
                        expected: "bool".into(),
                        got: unparse_expr(operand),
                    })?;
                    Ok(Value::Bool(!b))
                }
                other => Err(EvalError::Unsupported {
                    form: leak_static(other),
                }),
            }
        }
        Expr::BinOp { op, left, right } => eval_binop(env, op, left, right, rng, handlers),
        Expr::If {
            cond,
            then,
            otherwise,
        } => {
            let c = eval_full(env, cond, rng, handlers)?;
            let b = c.as_bool().ok_or_else(|| EvalError::TypeError {
                op: "if".into(),
                expected: "bool".into(),
                got: unparse_expr(cond),
            })?;
            if b {
                eval_full(env, then, rng, handlers)
            } else {
                eval_full(env, otherwise, rng, handlers)
            }
        }
        Expr::Let { name, value, body } => {
            let v = eval_full(env, value, rng, handlers)?;
            let next = env.bind(name, v);
            eval_full(&next, body, rng, handlers)
        }
        Expr::Match { scrutinee, cases } => {
            let value = eval_full(env, scrutinee, rng, handlers)?;
            let (body, scope) = select_match(env, scrutinee, &value, cases)?;
            eval_full(&scope, body, rng, handlers)
        }
        Expr::Do { body } => {
            let mut cur_env = env.clone();
            let mut last = Value::Symbol("unit".into());
            for stmt in body {
                match stmt {
                    DoStmt::Let { name, value } => {
                        let v = eval_full(&cur_env, value, rng, handlers)?;
                        cur_env = cur_env.bind(name, v);
                    }
                    DoStmt::Yield { value } | DoStmt::Expr { value } => {
                        last = eval_full(&cur_env, value, rng, handlers)?;
                    }
                }
            }
            Ok(last)
        }
        Expr::Perform { op, args } => {
            let vs = args
                .iter()
                .map(|a| eval_full(env, a, rng, handlers))
                .collect::<Result<Vec<_>, _>>()?;
            if let Some((params, body)) = handlers.dispatch(op) {
                let bindings = params
                    .iter()
                    .cloned()
                    .zip(vs.iter().cloned())
                    .collect::<Vec<_>>();
                let inner_env = env.bind_many(bindings);
                return eval_full(&inner_env, &body, rng, handlers);
            }
            if let Some(notices) = &mut handlers.hook_notices {
                dispatch_hook_effect(op, &vs, notices)?;
                return Ok(Value::Symbol("unit".into()));
            }
            Ok(Value::Effect {
                op: op.clone(),
                args: vs,
            })
        }
        Expr::WithInstance { .. } => Err(EvalError::Unsupported {
            form: "scoped effect instance requires typed preparation",
        }),
        Expr::Branch { tag, body } => {
            let v = eval_full(env, body, rng, handlers)?;
            Ok(Value::Branch {
                tag: tag.clone(),
                body: Box::new(v),
            })
        }
        Expr::Commit { tag } => Ok(Value::Commit { tag: tag.clone() }),
        Expr::WeightedChoice { items, .. } => weighted_choice(env, items, rng, handlers),
        Expr::Seed { body, .. } => eval_full(env, body, rng, handlers),
        Expr::Cycle { body } => Ok(Value::Stream {
            forever: false,
            body: Arc::new(*body.clone()),
            env: env.clone(),
        }),
        Expr::LoopForever { body } => Ok(Value::Stream {
            forever: true,
            body: Arc::new(*body.clone()),
            env: env.clone(),
        }),
        Expr::Arc { items, curve } => {
            let item_vals = items
                .iter()
                .map(|e| eval_full(env, e, rng, handlers))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Record {
                name: vec!["Arc".into()],
                fields: vec![
                    ("items".into(), Value::List(item_vals)),
                    ("curve".into(), Value::Symbol(curve.clone())),
                ],
            })
        }
        Expr::Automate {
            curve,
            from,
            to,
            span,
            unit,
        } => {
            let f = eval_full(env, from, rng, handlers)?;
            let t = eval_full(env, to, rng, handlers)?;
            let s = eval_full(env, span, rng, handlers)?;
            Ok(Value::Record {
                name: vec!["Automate".into()],
                fields: vec![
                    ("curve".into(), Value::Symbol(curve.clone())),
                    ("from".into(), f),
                    ("to".into(), t),
                    ("span".into(), s),
                    ("unit".into(), Value::Symbol(unit.clone())),
                ],
            })
        }
        Expr::Call {
            func, args, kwargs, ..
        } if kwargs.is_empty()
            && matches!(
                func.as_str(),
                "dist" | "mix" | "condition" | "temper" | "draw"
            ) =>
        {
            eval_distribution_call(env, func, args, rng, handlers)
        }
        // The forms below carry runtime meaning beyond pure
        // evaluation (transform application, zoom focus, function calls
        // into the transform / output / device crates). They keep the
        // unparsed source so a downstream pass can pick them up.
        Expr::Pipe { .. }
        | Expr::Compose { .. }
        | Expr::Stack { .. }
        | Expr::Call { .. }
        | Expr::FieldAccess { .. }
        | Expr::Index { .. }
        | Expr::Quote { .. }
        | Expr::At { .. } => {
            if handlers.hook_notices.is_some() {
                return Err(EvalError::Unsupported {
                    form: "deferred runtime expression in a lifecycle hook",
                });
            }
            Ok(Value::Opaque(unparse_expr(expr)))
        }
    }
}

fn eval_binop(
    env: &Env,
    op: &str,
    left: &Expr,
    right: &Expr,
    rng: &mut ChaCha8Rng,
    handlers: &mut HandlerStack,
) -> Result<Value, EvalError> {
    let l = eval_full(env, left, rng, handlers)?;
    let r = eval_full(env, right, rng, handlers)?;
    match op {
        "+" | "-" | "*" | "/" => {
            let lnum = l.as_number().ok_or_else(|| EvalError::TypeError {
                op: op.to_owned(),
                expected: "number".into(),
                got: unparse_expr(left),
            })?;
            let rnum = r.as_number().ok_or_else(|| EvalError::TypeError {
                op: op.to_owned(),
                expected: "number".into(),
                got: unparse_expr(right),
            })?;
            let out = match op {
                "+" => lnum + rnum,
                "-" => lnum - rnum,
                "*" => lnum * rnum,
                "/" => {
                    if rnum == 0.0 {
                        return Err(EvalError::DivByZero);
                    }
                    lnum / rnum
                }
                _ => unreachable!(),
            };
            Ok(Value::Number(out))
        }
        "==" => Ok(Value::Bool(l == r)),
        "!=" => Ok(Value::Bool(l != r)),
        "<" | "<=" | ">" | ">=" => {
            let lnum = l.as_number().ok_or_else(|| EvalError::TypeError {
                op: op.to_owned(),
                expected: "number".into(),
                got: unparse_expr(left),
            })?;
            let rnum = r.as_number().ok_or_else(|| EvalError::TypeError {
                op: op.to_owned(),
                expected: "number".into(),
                got: unparse_expr(right),
            })?;
            let b = match op {
                "<" => lnum < rnum,
                "<=" => lnum <= rnum,
                ">" => lnum > rnum,
                ">=" => lnum >= rnum,
                _ => unreachable!(),
            };
            Ok(Value::Bool(b))
        }
        "&&" => {
            let lb = l.as_bool().ok_or_else(|| EvalError::TypeError {
                op: "&&".into(),
                expected: "bool".into(),
                got: unparse_expr(left),
            })?;
            let rb = r.as_bool().ok_or_else(|| EvalError::TypeError {
                op: "&&".into(),
                expected: "bool".into(),
                got: unparse_expr(right),
            })?;
            Ok(Value::Bool(lb && rb))
        }
        other => Err(EvalError::Unsupported {
            form: leak_static(other),
        }),
    }
}

/// Evaluate deterministic score selectors without exposing the pattern registry,
/// stochastic generators or effect handlers to a guard.
pub(crate) fn eval_selector(env: &Env, expr: &Expr) -> Result<Value, EvalError> {
    if !is_selector_expr(expr) {
        return Err(type_error(
            "score selector",
            "a pure scalar expression",
            expr,
        ));
    }
    eval(env, expr)
}

pub(crate) fn selector_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Identifier { name, .. } => Some(name.clone()),
        Expr::QualifiedIdent { parts, .. } => Some(parts.join(".")),
        Expr::FieldAccess { obj, field_name } => {
            Some(format!("{}.{field_name}", selector_path(obj)?))
        }
        _ => None,
    }
}

fn is_selector_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Number { .. }
        | Expr::Fraction { .. }
        | Expr::PitchAtom { .. }
        | Expr::Symbol { .. }
        | Expr::StringLit { .. }
        | Expr::Identifier { .. }
        | Expr::QualifiedIdent { .. }
        | Expr::Hole { .. } => true,
        Expr::FieldAccess { obj, .. } => is_selector_expr(obj),
        Expr::Unary { .. }
        | Expr::BinOp { .. }
        | Expr::If { .. }
        | Expr::Let { .. }
        | Expr::Variant { .. }
        | Expr::RecordExpr { .. }
        | Expr::TupleExpr { .. } => crate::transform_checks::expr_children(expr)
            .into_iter()
            .all(is_selector_expr),
        _ => false,
    }
}

pub(crate) fn is_selector_binding(env: &Env, expr: &Expr) -> bool {
    match expr {
        Expr::Identifier { .. } | Expr::QualifiedIdent { .. } | Expr::FieldAccess { .. } => {
            selector_path(expr).is_some_and(|name| env.lookup(&name).is_some())
        }
        Expr::If { .. } | Expr::Let { .. } => false,
        _ => is_selector_expr(expr),
    }
}

pub(crate) fn selector_bool(env: &Env, expr: &Expr, context: &str) -> Result<bool, EvalError> {
    eval_selector(env, expr)?
        .as_bool()
        .ok_or_else(|| type_error(context, "bool", expr))
}

pub(crate) fn select_match<'a>(
    env: &Env,
    scrutinee: &Expr,
    value: &Value,
    cases: &'a [MatchCase],
) -> Result<(&'a Expr, Env), EvalError> {
    for case in cases {
        let Some(bound) = match_pat(&case.pat, value) else {
            continue;
        };
        let scope = env.bind_many(bound);
        if let Some(guard) = &case.guard
            && !selector_bool(&scope, guard, "match guard")?
        {
            continue;
        }
        return Ok((&case.body, scope));
    }
    Err(EvalError::NoMatch {
        scrutinee: unparse_expr(scrutinee),
    })
}

pub(crate) fn destructure(env: &Env, pat: &MatchPattern, value: &Value) -> Result<Env, EvalError> {
    let bindings = match_pat(pat, value).ok_or_else(|| EvalError::NoMatch {
        scrutinee: crate::unparse::unparse_match_pattern(pat),
    })?;
    let mut names = std::collections::BTreeSet::new();
    if let Some((name, _)) = bindings.iter().find(|(name, _)| !names.insert(name)) {
        return Err(EvalError::TypeError {
            op: "destructuring".into(),
            expected: "unique names".into(),
            got: name.clone(),
        });
    }
    Ok(env.bind_many(bindings))
}

fn match_pat(pat: &MatchPattern, value: &Value) -> Option<Vec<(String, Value)>> {
    match pat {
        MatchPattern::Record { fields } => {
            let Value::Record { fields: values, .. } = value else {
                return None;
            };
            let mut bindings = Vec::new();
            for field in fields {
                let (_, value) = values.iter().find(|(name, _)| *name == field.name)?;
                bindings.extend(match_pat(&field.pat, value)?);
            }
            Some(bindings)
        }
        MatchPattern::Tuple { items } => {
            let Value::Tuple(values) = value else {
                return None;
            };
            if items.len() != values.len() {
                return None;
            }
            let mut bindings = Vec::new();
            for (item, value) in items.iter().zip(values) {
                bindings.extend(match_pat(item, value)?);
            }
            Some(bindings)
        }
        MatchPattern::Variant { label, payload } => match value {
            Value::Variant {
                label: found,
                payload: Some(value),
            } if found == label => match_pat(payload, value),
            _ => None,
        },
        MatchPattern::Wildcard => Some(Vec::new()),
        MatchPattern::Identifier { name } => Some(vec![(name.clone(), value.clone())]),
        MatchPattern::Symbol { name } => match value {
            Value::Symbol(s) if s == name => Some(Vec::new()),
            Value::Variant {
                label,
                payload: None,
            } if label == name => Some(Vec::new()),
            _ => None,
        },
        MatchPattern::Integer { value: v } => match value {
            Value::Number(n) if (*n - *v as f64).abs() < f64::EPSILON => Some(Vec::new()),
            _ => None,
        },
        MatchPattern::StringLit { value: v } => match value {
            Value::Str(s) if s == v => Some(Vec::new()),
            _ => None,
        },
    }
}

/// Draw one value from `items` weighted by the first element of each
/// `(weight, value)` tuple. Weights must be non-negative finite
/// numbers; ZeroWeight is reported if the sum is non-positive.
fn weighted_choice(
    env: &Env,
    items: &[Expr],
    rng: &mut ChaCha8Rng,
    handlers: &mut HandlerStack,
) -> Result<Value, EvalError> {
    if items.is_empty() {
        return Err(EvalError::EmptyChoice);
    }
    // Each item must be a tuple `(weight, body)`.
    let mut entries: Vec<(f64, &Expr)> = Vec::with_capacity(items.len());
    for item in items {
        let (w_expr, body_expr) = tuple_pair(item)?;
        let w_val = eval_full(env, w_expr, rng, handlers)?;
        let w = w_val.as_number().ok_or_else(|| EvalError::TypeError {
            op: "weighted_choice".into(),
            expected: "numeric weight".into(),
            got: unparse_expr(w_expr),
        })?;
        if !w.is_finite() || w < 0.0 {
            return Err(EvalError::TypeError {
                op: "weighted_choice".into(),
                expected: "non-negative finite weight".into(),
                got: unparse_expr(w_expr),
            });
        }
        entries.push((w, body_expr));
    }
    let weights = quantize_weights(
        &entries
            .iter()
            .map(|(weight, _)| *weight)
            .collect::<Vec<_>>(),
        "weighted_choice",
    )?;
    let mass = Mass::weighted(weights.into_iter().zip(0..entries.len()))
        .map_err(|error| distribution_error("weighted_choice", error))?;
    let path = SeedPath::root(rng.random::<u64>());
    eval_full(env, entries[mass.sample(&path)].1, rng, handlers)
}

fn eval_distribution_call(
    env: &Env,
    func: &str,
    args: &[Expr],
    rng: &mut ChaCha8Rng,
    handlers: &mut HandlerStack,
) -> Result<Value, EvalError> {
    match func {
        "dist" => {
            let mut entries = Vec::with_capacity(args.len());
            for entry in args {
                let value = eval_full(env, entry, rng, handlers)?;
                let Value::Tuple(parts) = value else {
                    return Err(type_error(func, "(weight, integer) tuple", entry));
                };
                if parts.len() != 2 {
                    return Err(type_error(func, "(weight, integer) tuple", entry));
                }
                entries.push((
                    exact_u64(&parts[0], func, "non-negative integer weight")?,
                    exact_i64(&parts[1], func, "integer support value")?,
                ));
            }
            Mass::weighted(entries)
                .map(Value::Dist)
                .map_err(|error| distribution_error(func, error))
        }
        "mix" => {
            let [parts_expr] = args else {
                return Err(type_error_source(
                    func,
                    "one list of (weight, distribution) tuples",
                ));
            };
            let Value::List(values) = eval_full(env, parts_expr, rng, handlers)? else {
                return Err(type_error(
                    func,
                    "list of (weight, distribution) tuples",
                    parts_expr,
                ));
            };
            let mut parts = Vec::with_capacity(values.len());
            for value in values {
                let Value::Tuple(tuple) = value else {
                    return Err(type_error_source(
                        func,
                        "list of (weight, distribution) tuples",
                    ));
                };
                if tuple.len() != 2 {
                    return Err(type_error_source(
                        func,
                        "list of (weight, distribution) tuples",
                    ));
                }
                let weight = exact_u64(&tuple[0], func, "non-negative integer weight")?;
                let Value::Dist(dist) = &tuple[1] else {
                    return Err(type_error_source(func, "distribution mixture part"));
                };
                parts.push((weight, dist.clone()));
            }
            Mass::mix(&parts)
                .map(Value::Dist)
                .map_err(|error| distribution_error(func, error))
        }
        "condition" => {
            let [dist_expr, predicate_expr] = args else {
                return Err(type_error_source(func, "distribution and predicate symbol"));
            };
            let Value::Dist(dist) = eval_full(env, dist_expr, rng, handlers)? else {
                return Err(type_error(func, "distribution", dist_expr));
            };
            let Value::Symbol(predicate) = eval_full(env, predicate_expr, rng, handlers)? else {
                return Err(type_error(func, "predicate symbol", predicate_expr));
            };
            let conditioned = match predicate.as_str() {
                "even" => dist.condition(|value| value.rem_euclid(2) == 0),
                "odd" => dist.condition(|value| value.rem_euclid(2) == 1),
                "positive" => dist.condition(|value| *value > 0),
                "nonnegative" => dist.condition(|value| *value >= 0),
                "midi" => dist.condition(|value| (0..=127).contains(value)),
                "in_field" => {
                    return Ok(Value::DeferredCondition { dist, predicate });
                }
                _ => return Err(EvalError::UnknownPredicate { predicate }),
            }
            .map_err(|error| distribution_error(func, error))?;
            conditioned
                .map(Value::Dist)
                .ok_or(EvalError::EmptyCondition { predicate })
        }
        "temper" => {
            let [dist_expr, beta_expr] = args else {
                return Err(type_error_source(
                    func,
                    "distribution and non-negative exponent",
                ));
            };
            let Value::Dist(dist) = eval_full(env, dist_expr, rng, handlers)? else {
                return Err(type_error(func, "distribution", dist_expr));
            };
            let beta_value = eval_full(env, beta_expr, rng, handlers)?;
            let beta = beta_value
                .as_number()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .ok_or_else(|| type_error(func, "non-negative finite exponent", beta_expr))?;
            if beta > u64::MAX as f64 / TEMPER_BETA_SCALE as f64 {
                return Err(type_error(func, "representable exponent", beta_expr));
            }
            let ratio = Ratio::new(
                (beta * TEMPER_BETA_SCALE as f64).round() as u64,
                TEMPER_BETA_SCALE,
            );
            dist.temper(ratio)
                .map(Value::Dist)
                .map_err(|error| distribution_error(func, error))
        }
        "draw" => {
            let [dist_expr] = args else {
                return Err(type_error_source(func, "one distribution"));
            };
            let Value::Dist(dist) = eval_full(env, dist_expr, rng, handlers)? else {
                return Err(type_error(func, "distribution", dist_expr));
            };
            Ok(Value::Number(
                dist.sample(&SeedPath::root(rng.random::<u64>())) as f64,
            ))
        }
        _ => unreachable!("distribution call guard admits only known functions"),
    }
}

fn exact_u64(value: &Value, op: &str, expected: &str) -> Result<u64, EvalError> {
    let Some(number) = value.as_number() else {
        return Err(type_error_source(op, expected));
    };
    if !number.is_finite() || number < 0.0 || number.fract() != 0.0 || number > u64::MAX as f64 {
        return Err(type_error_source(op, expected));
    }
    Ok(number as u64)
}

fn exact_i64(value: &Value, op: &str, expected: &str) -> Result<i64, EvalError> {
    let Some(number) = value.as_number() else {
        return Err(type_error_source(op, expected));
    };
    if !number.is_finite()
        || number.fract() != 0.0
        || number < i64::MIN as f64
        || number > i64::MAX as f64
    {
        return Err(type_error_source(op, expected));
    }
    Ok(number as i64)
}

fn type_error(op: &str, expected: &str, got: &Expr) -> EvalError {
    EvalError::TypeError {
        op: op.to_owned(),
        expected: expected.to_owned(),
        got: unparse_expr(got),
    }
}

fn type_error_source(op: &str, expected: &str) -> EvalError {
    EvalError::TypeError {
        op: op.to_owned(),
        expected: expected.to_owned(),
        got: "runtime value".to_owned(),
    }
}

fn distribution_error(op: &str, error: MassError) -> EvalError {
    match (op, error) {
        ("weighted_choice", MassError::Empty) => EvalError::EmptyChoice,
        ("weighted_choice", MassError::ZeroTotal) => EvalError::ZeroWeight,
        _ => EvalError::Distribution {
            op: op.to_owned(),
            detail: error.to_string(),
        },
    }
}

fn quantize_weights(weights: &[f64], op: &str) -> Result<Vec<u64>, EvalError> {
    if weights.is_empty() {
        return Err(if op == "weighted_choice" {
            EvalError::EmptyChoice
        } else {
            EvalError::Distribution {
                op: op.to_owned(),
                detail: MassError::Empty.to_string(),
            }
        });
    }
    if weights
        .iter()
        .any(|weight| !weight.is_finite() || *weight < 0.0)
    {
        return Err(type_error_source(op, "non-negative finite weights"));
    }
    let total = weights.iter().sum::<f64>();
    if total <= 0.0 || !total.is_finite() {
        return Err(if op == "weighted_choice" {
            EvalError::ZeroWeight
        } else {
            EvalError::Distribution {
                op: op.to_owned(),
                detail: MassError::ZeroTotal.to_string(),
            }
        });
    }
    Ok(weights
        .iter()
        .map(|weight| {
            if *weight == 0.0 {
                0
            } else {
                ((*weight / total) * WEIGHT_GRID).round().max(1.0) as u64
            }
        })
        .collect())
}

fn tuple_pair(expr: &Expr) -> Result<(&Expr, &Expr), EvalError> {
    match expr {
        Expr::TupleExpr { items } if items.len() == 2 => Ok((&items[0], &items[1])),
        _ => Err(EvalError::TypeError {
            op: "weighted_choice".into(),
            expected: "(weight, value) tuple".into(),
            got: unparse_expr(expr),
        }),
    }
}

// `EvalError::TypeError`'s `op` field is `String` but `Unsupported`'s
// `form` is `&'static str`. The evaluator dispatches dynamically on
// the operator string and rarely needs to escalate to Unsupported;
// when it does, we leak the string into a static slice once for the
// lifetime of the process. This is bounded by the number of distinct
// unsupported operators (one or two in practice) and avoids a less
// honest `EvalError::UnsupportedDyn(String)` variant.
fn leak_static(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn eval_let_in(source: &str) -> Result<Value, EvalError> {
        // `source` is expected to be a `let x = EXPR\n` declaration;
        // we extract EXPR and evaluate it under an empty env.
        let prog = parse(source).unwrap();
        match &prog.statements[0] {
            crate::ast::Stmt::LetDecl { value, .. } => eval(&Env::empty(), value),
            other => panic!("expected LetDecl, got {other:?}"),
        }
    }

    #[test]
    fn arithmetic() {
        assert_eq!(
            eval_let_in("let r = 1 + 2 * 3\n").unwrap(),
            Value::Number(7.0)
        );
        assert_eq!(
            eval_let_in("let r = (1 + 2) * 3\n").unwrap(),
            Value::Number(9.0)
        );
    }

    #[test]
    fn comparison_and_logical() {
        assert_eq!(eval_let_in("let r = 1 < 2\n").unwrap(), Value::Bool(true));
        assert_eq!(eval_let_in("let r = 1 == 2\n").unwrap(), Value::Bool(false));
        assert_eq!(
            eval_let_in("let r = 1 < 2 && 2 < 3\n").unwrap(),
            Value::Bool(true)
        );
    }

    #[test]
    fn division_by_zero_errors() {
        let err = eval_let_in("let r = 1.0 / 0.0\n").unwrap_err();
        assert!(matches!(err, EvalError::DivByZero));
    }

    #[test]
    fn if_then_else() {
        assert_eq!(
            eval_let_in("let r = if 1 < 2 then 10 else 20\n").unwrap(),
            Value::Number(10.0)
        );
    }

    #[test]
    fn let_in_evaluates_local_binding() {
        assert_eq!(
            eval_let_in("let r = let x = 5 in x * 2\n").unwrap(),
            Value::Number(10.0)
        );
    }

    #[test]
    fn weighted_choice_picks_only_nonzero_weight() {
        // With (0.0, 'a') + (1.0, 'b'), the only feasible draw is 'b'.
        let v = eval_let_in("let r = weighted_choice [(0.0, 'a'), (1.0, 'b')]\n").unwrap();
        assert_eq!(v, Value::Str("b".into()));
    }

    #[test]
    fn finite_distribution_combinators_evaluate_exactly() {
        let dist = eval_let_in("let r = dist { 60: 3, 62: 1 }\n").unwrap();
        let Value::Dist(dist) = dist else {
            panic!("expected exact finite distribution");
        };
        assert_eq!(dist.weight_of(&60), Ratio::new(3, 4));
        assert_eq!(dist.weight_of(&62), Ratio::new(1, 4));

        let mixed = eval_let_in(
            "let r = let a = dist { 60: 3, 62: 1 } in mix [(2, a), (1, dist { 64: 1 })]\n",
        )
        .unwrap();
        let Value::Dist(mixed) = mixed else {
            panic!("expected mixed distribution");
        };
        assert_eq!(mixed.weight_of(&60), Ratio::new(1, 2));
        assert_eq!(mixed.weight_of(&64), Ratio::new(1, 3));

        let even = eval_let_in("let r = condition dist { 60: 1, 61: 1 } by :even\n").unwrap();
        assert_eq!(even, Value::Dist(Mass::point(60)));

        let uniform = eval_let_in("let r = temper dist { 60: 9, 62: 1 } by 0.0\n").unwrap();
        let Value::Dist(uniform) = uniform else {
            panic!("expected tempered distribution");
        };
        assert_eq!(uniform.weight_of(&60), Ratio::new(1, 2));
        assert_eq!(uniform.weight_of(&62), Ratio::new(1, 2));
    }

    #[test]
    fn in_field_condition_is_deferred_without_harmonic_context() {
        let value = eval_let_in("let r = condition dist { 60: 1, 61: 1 } by :in_field\n").unwrap();
        assert!(matches!(
            value,
            Value::DeferredCondition {
                predicate,
                ..
            } if predicate == "in_field"
        ));
    }

    #[test]
    fn draw_is_reproducible_for_equal_rng_seeds() {
        let program = parse("let r = draw dist { 60: 3, 67: 1 }\n").unwrap();
        let crate::ast::Stmt::LetDecl { value, .. } = &program.statements[0] else {
            panic!("expected let declaration");
        };
        let mut left = ChaCha8Rng::seed_from_u64(91);
        let mut right = ChaCha8Rng::seed_from_u64(91);
        assert_eq!(
            eval_with(&Env::empty(), value, &mut left).unwrap(),
            eval_with(&Env::empty(), value, &mut right).unwrap()
        );
    }

    #[test]
    fn empty_condition_and_zero_mass_are_clear_errors() {
        assert!(matches!(
            eval_let_in("let r = dist { 60: 0 }\n"),
            Err(EvalError::Distribution { .. })
        ));
        assert!(matches!(
            eval_let_in("let r = condition dist { 61: 1 } by :even\n"),
            Err(EvalError::EmptyCondition { .. })
        ));
    }

    #[test]
    fn cycle_yields_stream_value() {
        let v = eval_let_in("let r = cycle \"bd ~ bd ~\"\n").unwrap();
        assert!(matches!(v, Value::Stream { forever: false, .. }));
    }

    #[test]
    fn loop_forever_unbound_body_errors() {
        // `step` is unbound, so eval surfaces Unbound.
        let v = eval_let_in("let r = loop forever step\n").unwrap();
        // Streams are lazy: body is captured, not evaluated yet, so
        // this succeeds and returns a Stream.
        assert!(matches!(v, Value::Stream { forever: true, .. }));
    }

    #[test]
    fn list_and_tuple_evaluate_componentwise() {
        let v = eval_let_in("let r = [1, 2, 3]\n").unwrap();
        assert_eq!(
            v,
            Value::List(vec![
                Value::Number(1.0),
                Value::Number(2.0),
                Value::Number(3.0)
            ])
        );
        let v = eval_let_in("let r = (1, 2)\n").unwrap();
        assert_eq!(
            v,
            Value::Tuple(vec![Value::Number(1.0), Value::Number(2.0)])
        );
    }

    #[test]
    fn record_expr_evaluates_field_assignments() {
        let v = eval_let_in("let r = Event { t=120, d=240, p=60 }\n").unwrap();
        match v {
            Value::Record { name, fields } => {
                assert_eq!(name, vec!["Event".to_owned()]);
                assert_eq!(fields.len(), 3);
                assert_eq!(fields[0].0, "t");
                assert_eq!(fields[0].1, Value::Number(120.0));
            }
            other => panic!("expected record, got {other:?}"),
        }
    }

    #[test]
    fn perform_yields_effect_value() {
        let v = eval_let_in("let r = perform ask(:density)\n").unwrap();
        match v {
            Value::Effect { op, args } => {
                assert_eq!(op, "ask");
                assert_eq!(args, vec![Value::Symbol("density".into())]);
            }
            other => panic!("expected effect, got {other:?}"),
        }
    }

    #[test]
    fn handler_dispatch_runs_clause_body() {
        // Build an `improv kernel walk on lead where handler ...`
        // program, push its handler onto the stack, then evaluate a
        // perform expression that should hit it.
        let prog =
            parse("improv kernel walk on lead where\n    handler\n        ask(q) -> q\n").unwrap();
        let handler_clauses = match &prog.statements[0] {
            crate::ast::Stmt::ImprovDecl { handler, .. } => handler.clone(),
            other => panic!("expected improv, got {other:?}"),
        };
        let mut handlers = HandlerStack::new();
        handlers.push(&handler_clauses);
        let perform = parse("let r = perform ask(:density)\n").unwrap();
        let body = match &perform.statements[0] {
            crate::ast::Stmt::LetDecl { value, .. } => value.clone(),
            other => panic!("expected let, got {other:?}"),
        };
        let mut rng = ChaCha8Rng::seed_from_u64(0);
        let v = eval_with_handlers(&Env::empty(), &body, &mut rng, &mut handlers).unwrap();
        // The handler returns `q`, which we bound to `:density`.
        assert_eq!(v, Value::Symbol("density".into()));
    }

    #[test]
    fn branch_and_commit() {
        let v = eval_let_in("let r = branch :try 42\n").unwrap();
        match v {
            Value::Branch { tag, body } => {
                assert_eq!(tag, "try");
                assert_eq!(*body, Value::Number(42.0));
            }
            other => panic!("expected branch, got {other:?}"),
        }
        let v = eval_let_in("let r = commit :try\n").unwrap();
        assert_eq!(v, Value::Commit { tag: "try".into() });
    }
}
