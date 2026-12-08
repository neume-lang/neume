//! Persistent, seeded evaluation sessions for interactive use.
//!
//! [`EvalSession`] makes the expression evaluator load-bearing by
//! retaining its lexical environment, random-number generator, and
//! handler stack across source lines. A top-level `let` extends the
//! retained environment; a bare expression observes that environment.

use std::fmt;

use neume_core::{MidiEvent, Pattern};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use crate::ast::{Program, Stmt};
use crate::eval::{Env, EvalError, HandlerStack, Value, eval_with_handlers};
use crate::mini::{MiniError, MiniOptions, parse_mini};
use crate::unparse::unparse_expr;
use crate::{WalkError, parse};

const EVAL_BINDING: &str = "__eval__";
const MAX_STREAM_DEPTH: usize = 32;

/// Result of evaluating one interactive source line.
#[derive(Clone, Debug, PartialEq)]
pub enum EvalOutcome {
    /// A top-level `let` evaluated and persisted its binding.
    Bound {
        /// Bound identifier.
        name: String,
        /// Evaluated value retained in the session environment.
        value: Value,
    },
    /// A bare expression evaluated without adding a binding.
    Value(Value),
}

impl EvalOutcome {
    /// Borrow the value produced by either outcome shape.
    #[must_use]
    pub const fn value(&self) -> &Value {
        match self {
            Self::Bound { value, .. } | Self::Value(value) => value,
        }
    }

    /// Whether this outcome changed the session's program state.
    #[must_use]
    pub const fn changes_program(&self) -> bool {
        matches!(self, Self::Bound { .. })
    }
}

impl fmt::Display for EvalOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bound { name, value } => write!(formatter, "{name} = {}", render_value(value)),
            Self::Value(value) => formatter.write_str(&render_value(value)),
        }
    }
}

/// A music-denoting evaluation result lowered for live scheduling.
#[derive(Clone, Debug, PartialEq)]
pub struct EvalMusic {
    /// Materialized MIDI events.
    pub pattern: Pattern<MidiEvent>,
    /// Whether the evaluated expression denoted a repeating stream.
    pub looping: bool,
}

/// Errors raised while parsing, evaluating, or lowering a REPL line.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The line did not parse as a declaration or wrapped expression.
    #[error(transparent)]
    Parse(#[from] WalkError),
    /// The line parsed as a statement that interactive evaluation
    /// does not execute.
    #[error("interactive evaluation accepts a `let` binding or a bare expression")]
    UnsupportedStatement,
    /// More than one top-level statement was supplied.
    #[error("interactive evaluation accepts exactly one line")]
    MultipleStatements,
    /// Expression evaluation failed.
    #[error(transparent)]
    Eval(#[from] EvalError),
    /// Mini-notation materialization failed.
    #[error(transparent)]
    Mini(#[from] MiniError),
    /// Nested stream wrappers exceeded the defensive lowering bound.
    #[error("music stream nesting exceeds {MAX_STREAM_DEPTH} levels")]
    StreamDepth,
}

/// Persistent evaluator state for a live-coding session.
pub struct EvalSession {
    seed: u64,
    env: Env,
    rng: ChaCha8Rng,
    handlers: HandlerStack,
    program: Program,
}

impl EvalSession {
    /// Construct an empty session with deterministic random state.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            env: Env::empty(),
            rng: ChaCha8Rng::seed_from_u64(seed),
            handlers: HandlerStack::new(),
            program: Program::default(),
        }
    }

    /// Evaluate one top-level binding or bare expression.
    ///
    /// A successful `let name = value` transition persists `name` in
    /// the environment. Bare expressions are parsed by placing them
    /// in a private synthetic binding before walking the AST.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError`] for parse failures, unsupported
    /// statements, evaluator failures, or multiple statements.
    pub fn eval_line(&mut self, source: &str) -> Result<EvalOutcome, SessionError> {
        let source = source.trim();
        if source.is_empty() {
            return Err(SessionError::UnsupportedStatement);
        }

        let direct_source = format!("{source}\n");
        if let Ok(program) = parse(&direct_source) {
            match program.statements.as_slice() {
                [Stmt::LetDecl { name, value, .. }] => {
                    let evaluated =
                        eval_with_handlers(&self.env, value, &mut self.rng, &mut self.handlers)?;
                    self.env = self.env.bind(name, evaluated.clone());
                    let statement = program.statements[0].clone();
                    if let Some(existing) =
                        self.program.statements.iter_mut().find(|statement| {
                            matches!(statement, Stmt::LetDecl { name: bound, .. } if bound == name)
                        })
                    {
                        *existing = statement;
                    } else {
                        self.program.statements.push(statement);
                    }
                    return Ok(EvalOutcome::Bound {
                        name: name.clone(),
                        value: evaluated,
                    });
                }
                [_] => return Err(SessionError::UnsupportedStatement),
                statements if statements.len() > 1 => {
                    return Err(SessionError::MultipleStatements);
                }
                _ => {}
            }
        }

        let wrapped = format!("let {EVAL_BINDING} = {source}\n");
        let program = parse(&wrapped)?;
        let [Stmt::LetDecl { value, .. }] = program.statements.as_slice() else {
            return Err(if program.statements.len() > 1 {
                SessionError::MultipleStatements
            } else {
                SessionError::UnsupportedStatement
            });
        };
        let value = eval_with_handlers(&self.env, value, &mut self.rng, &mut self.handlers)?;
        Ok(EvalOutcome::Value(value))
    }

    /// Borrow the retained lexical environment.
    #[must_use]
    pub const fn env(&self) -> &Env {
        &self.env
    }

    /// Borrow the current whole-program state used for revision
    /// commits.
    #[must_use]
    pub const fn program(&self) -> &Program {
        &self.program
    }

    /// Replace the program context and rebuild its top-level lexical
    /// bindings from the original session seed.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError`] if a top-level `let` initializer cannot
    /// be evaluated.
    pub fn load_program(&mut self, program: Program) -> Result<(), EvalError> {
        self.env = Env::empty();
        self.rng = ChaCha8Rng::seed_from_u64(self.seed);
        self.handlers = HandlerStack::new();
        for statement in &program.statements {
            if let Stmt::LetDecl { name, value, .. } = statement {
                let evaluated =
                    eval_with_handlers(&self.env, value, &mut self.rng, &mut self.handlers)?;
                self.env = self.env.bind(name, evaluated);
            }
        }
        self.program = program;
        Ok(())
    }

    /// Materialize a mini-notation or stream value as MIDI.
    ///
    /// Non-music values return `Ok(None)`. Stream bodies are evaluated
    /// under their captured environment with this session's seeded
    /// RNG and handlers, then recursively lowered.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError`] when stream evaluation or
    /// mini-notation parsing fails.
    pub fn lower_music(
        &mut self,
        value: &Value,
        name: &str,
    ) -> Result<Option<EvalMusic>, SessionError> {
        self.lower_music_at_depth(value, name, 0)
    }

    fn lower_music_at_depth(
        &mut self,
        value: &Value,
        name: &str,
        depth: usize,
    ) -> Result<Option<EvalMusic>, SessionError> {
        if depth >= MAX_STREAM_DEPTH {
            return Err(SessionError::StreamDepth);
        }
        match value {
            Value::Mini(source) => {
                let options = MiniOptions {
                    name,
                    ..MiniOptions::default()
                };
                Ok(Some(EvalMusic {
                    pattern: parse_mini(source, &options)?,
                    looping: false,
                }))
            }
            Value::Stream { body, env, .. } => {
                let inner = eval_with_handlers(env, body, &mut self.rng, &mut self.handlers)?;
                let Some(mut music) = self.lower_music_at_depth(&inner, name, depth + 1)? else {
                    return Ok(None);
                };
                music.looping = true;
                Ok(Some(music))
            }
            _ => Ok(None),
        }
    }
}

/// Render an evaluator value for command-line and TUI status output.
#[must_use]
pub fn render_value(value: &Value) -> String {
    match value {
        Value::Number(number) if number.fract() == 0.0 => format!("{number:.0}"),
        Value::Number(number) => number.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Str(value) => format!("'{value}'"),
        Value::Symbol(value) => format!(":{value}"),
        Value::Pitch(midi) => midi.to_string(),
        Value::Mini(source) => format!("\"{source}\""),
        Value::PreparedScore(term) => unparse_expr(term),
        Value::Variant { label, payload } => payload.as_ref().map_or_else(
            || format!("variant :{label}"),
            |value| format!("variant :{label}({})", render_value(value)),
        ),
        Value::Fraction(numerator, denominator) => format!("{numerator}/{denominator}"),
        Value::List(values) => format!(
            "[{}]",
            values
                .iter()
                .map(render_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Tuple(values) => format!(
            "({})",
            values
                .iter()
                .map(render_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Dist(dist) => {
            let entries = dist
                .support()
                .map(|value| {
                    let weight = dist.weight_of(value);
                    format!("{value}: {}/{}", weight.numer(), weight.denom())
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("dist {{ {entries} }}")
        }
        Value::DeferredCondition { dist, predicate } => {
            format!(
                "condition {} by :{predicate}",
                render_value(&Value::Dist(dist.clone()))
            )
        }
        Value::Record { name, fields } => {
            let fields = fields
                .iter()
                .map(|(key, value)| format!("{key}={}", render_value(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({fields})", name.join("."))
        }
        Value::ModSource(expr) => unparse_expr(expr),
        Value::Opaque(source) => source.clone(),
        Value::Stream { forever, body, .. } => {
            let prefix = if *forever { "loop forever" } else { "cycle" };
            format!("<{prefix} {}>", unparse_expr(body))
        }
        Value::Effect { op, args } => format!(
            "<perform {op}({})>",
            args.iter().map(render_value).collect::<Vec<_>>().join(", ")
        ),
        Value::Branch { tag, body } => format!("<branch :{tag} {}>", render_value(body)),
        Value::Commit { tag } => format!("<commit :{tag}>"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn eval_session_persists_bindings_across_lines() {
        let mut session = EvalSession::new(7);
        assert_eq!(
            session.eval_line("let x = 3").unwrap(),
            EvalOutcome::Bound {
                name: "x".to_owned(),
                value: Value::Number(3.0),
            }
        );
        assert_eq!(
            session.eval_line("x + 1").unwrap(),
            EvalOutcome::Value(Value::Number(4.0))
        );
        assert_eq!(session.env().lookup("x"), Some(Value::Number(3.0)));
        assert_eq!(session.program().statements.len(), 1);
        session.eval_line("let x = 4").unwrap();
        assert_eq!(session.program().statements.len(), 1);
        assert_eq!(session.env().lookup("x"), Some(Value::Number(4.0)));
    }

    #[test]
    fn load_program_rebuilds_the_program_scope() {
        let mut session = EvalSession::new(19);
        session.eval_line("let stale = 1").unwrap();
        let program = parse("let root = 48\n").unwrap();
        session.load_program(program).unwrap();
        assert_eq!(session.env().lookup("stale"), None);
        assert_eq!(
            session.eval_line("root + 12").unwrap(),
            EvalOutcome::Value(Value::Number(60.0))
        );
    }

    proptest! {
        #[test]
        fn seeded_sessions_produce_identical_draw_sequences(
            seed in any::<u64>(),
            draws in 1usize..24,
        ) {
            let mut left = EvalSession::new(seed);
            let mut right = EvalSession::new(seed);
            let program = parse(
                "let __draw__ = weighted_choice [(1, 'a'), (1, 'b'), (1, 'c')]\n",
            )
            .unwrap();
            let Stmt::LetDecl { value, .. } = &program.statements[0] else {
                unreachable!("the fixed property fixture is a let declaration");
            };
            for _ in 0..draws {
                let left_value = eval_with_handlers(
                    &left.env,
                    value,
                    &mut left.rng,
                    &mut left.handlers,
                )
                .unwrap();
                let right_value = eval_with_handlers(
                    &right.env,
                    value,
                    &mut right.rng,
                    &mut right.handlers,
                )
                .unwrap();
                prop_assert_eq!(left_value, right_value);
            }
        }
    }

    #[test]
    fn stream_value_lowers_to_a_looping_midi_pattern() {
        let mut session = EvalSession::new(11);
        let outcome = session.eval_line("cycle \"60 ~ 64 ~\"").unwrap();
        let music = session
            .lower_music(outcome.value(), "__eval__")
            .unwrap()
            .expect("stream is music-denoting");
        assert!(music.looping);
        assert_eq!(music.pattern.events().len(), 2);
    }

    #[test]
    fn rendered_integral_number_omits_decimal_suffix() {
        assert_eq!(EvalOutcome::Value(Value::Number(3.0)).to_string(), "3");
    }
}
