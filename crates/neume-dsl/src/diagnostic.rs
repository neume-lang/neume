//! Rust-style diagnostic carrier for parser and schedule errors.
//!
//! A [`Diagnostic`] bundles the bare error message with everything a
//! pretty renderer needs:
//!
//! - the source `path` and byte offset (when known);
//! - a derived `(row, col)` for the offset, 1-based;
//! - a `snippet` of the offending line, plus a `caret_col`
//!   highlighting the exact column inside it;
//! - zero or more `hints` of the form `"did you mean `foo`?"`,
//!   `"`humanize` is declared on line 7"`, etc.
//!
//! The renderer ([`Diagnostic::render`]) emits Rust-style multi-line
//! output identical in spirit to `rustc`'s diagnostics: an
//! `error[CODE]: message` header, a `--> file:row:col` arrow, the
//! offending source line, a caret marker, and any number of `help:`
//! lines. Hosts that want richer (coloured) rendering walk the
//! struct directly and apply their own styling.

use crate::ast::Span;
use crate::schedule::ScheduleError;
use crate::walk::WalkError;

/// Stable, short diagnostic identifier (`E0001`, `E0007`, …) used by
/// hosts that want compiler-style error codes. The mapping is
/// best-effort and exists only so cross-referencing in docs / chat
/// is stable.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticCode(pub &'static str);

/// Severity of a diagnostic. The schedule layer surfaces errors;
/// callers such as the TUI use this enum for uniform colours and icons.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Fatal: prevents the program from being loaded or run.
    Error,
    /// Non-fatal: the program still runs but with reduced surface.
    Warning,
}

/// One source-locatable diagnostic.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    /// `error` / `warning`.
    pub severity: Severity,
    /// Short stable code (e.g. `E_PARSE`, `E_UNKNOWN_TRANSFORM`).
    pub code: DiagnosticCode,
    /// Human-readable headline.
    pub message: String,
    /// Source file path (or pseudo-path like `"scratch"`).
    pub path: String,
    /// Source byte offset where the error was first noticed.
    pub byte: Option<usize>,
    /// 1-based row computed from `byte`. `None` when the byte offset
    /// is unknown.
    pub row: Option<usize>,
    /// 1-based column (UTF-8 byte column within the row).
    pub col: Option<usize>,
    /// The offending line, with trailing newline stripped. Empty
    /// when the byte offset is unknown.
    pub snippet: String,
    /// Column (1-based) of the caret marker inside `snippet`.
    pub caret_col: Option<usize>,
    /// Optional `^^^^` highlight length (defaults to 1 character).
    pub caret_len: usize,
    /// Rust-style `help:` hints, in display order.
    pub hints: Vec<String>,
}

impl Diagnostic {
    /// Construct a diagnostic for a rejected lifecycle operation.
    #[must_use]
    pub fn from_hook_error(err: &crate::lifecycle::HookError, source: &str, path: &str) -> Self {
        let mut diagnostic =
            Self::scaffold(DiagnosticCode("E_LIFECYCLE_HOOK"), err.to_string(), path);
        diagnostic.set_byte(
            (!err.span.is_empty()).then_some(err.span.start as usize),
            source,
        );
        diagnostic
    }

    /// Construct a Diagnostic from a parser [`WalkError`]. The
    /// `source` text is needed to derive the `(row, col)` from the
    /// byte offset and to slice out the snippet.
    #[must_use]
    pub fn from_walk_error(err: &WalkError, source: &str, path: &str) -> Self {
        let (code, byte, primary_message) = match err {
            WalkError::SyntaxError { byte, snippet } => (
                DiagnosticCode("E_PARSE"),
                Some(*byte),
                format!("syntax error near `{}`", trim_snippet(snippet)),
            ),
            WalkError::UnknownNode {
                position,
                kind,
                byte,
            } => (
                DiagnosticCode("E_PARSE"),
                Some(*byte),
                format!("unexpected {position}: tree-sitter node `{kind}`"),
            ),
            WalkError::MissingField { kind, field } => (
                DiagnosticCode("E_PARSE"),
                None,
                format!("`{kind}` is missing required field `{field}`"),
            ),
            WalkError::InvalidPitch { token } => (
                DiagnosticCode("E_PARSE"),
                None,
                format!("`{token}` is not a valid pitch atom"),
            ),
            WalkError::LanguageInstall => (
                DiagnosticCode("E_PARSE"),
                None,
                "could not install the neume tree-sitter language".to_string(),
            ),
            WalkError::ParseFailed => (
                DiagnosticCode("E_PARSE"),
                None,
                "tree-sitter parser returned no tree".to_string(),
            ),
            WalkError::InvalidSourceRange { .. } => {
                (DiagnosticCode("E_PARSE"), None, err.to_string())
            }
            WalkError::ParseWorkLimit { .. } => {
                (DiagnosticCode("E_PARSE_LIMIT"), None, err.to_string())
            }
            WalkError::SyntaxDepthLimit { byte, .. } => (
                DiagnosticCode("E_PARSE_LIMIT"),
                Some(*byte),
                err.to_string(),
            ),
        };
        let mut d = Self::scaffold(code, primary_message, path);
        d.set_byte(byte, source);
        // Parser-specific hints.
        if let WalkError::SyntaxError { .. } = err {
            d.hints.push(
                "check for unbalanced quotes, brackets, or `end`s in the surrounding block"
                    .to_string(),
            );
        }
        if let WalkError::InvalidPitch { token } = err {
            d.hints.push(format!(
                "expected a MIDI note name like `C4`, `Eb5`, or an integer 0..=127 (got `{token}`)",
            ));
        }
        d
    }

    /// Construct a Diagnostic from a [`ScheduleError`]. `program`,
    /// when supplied, is consulted to build "did you mean …?" hints
    /// from the surrounding declarations.
    #[must_use]
    pub fn from_schedule_error(
        err: &ScheduleError,
        program: Option<&crate::ast::Program>,
        source: &str,
        path: &str,
    ) -> Self {
        let mut d = match err {
            ScheduleError::BusProjection(error) => {
                let mut d = Self::scaffold_with_hint(
                    DiagnosticCode("E_BUS_PROJECTION"),
                    error.to_string(),
                    path,
                    "start with a previously declared bus, then apply pattern transforms before audio inserts",
                );
                d.set_byte(
                    diagnostic_byte(Some(error.span), &error.bus, source),
                    source,
                );
                d
            }
            ScheduleError::Elaboration {
                summary,
                diagnostics,
            } => {
                let mut diagnostic = Self::scaffold_with_hint(
                    DiagnosticCode("E_ELABORATION"),
                    format!("typed elaboration failed: {summary}"),
                    path,
                    "resolve the reported package, sort, constructor, or type error before scheduling",
                );
                if let Some(first) = diagnostics.first() {
                    diagnostic.set_byte(diagnostic_byte(Some(first.primary), "", source), source);
                }
                diagnostic
            }
            ScheduleError::StructuralRealization { detail } => Self::scaffold_with_hint(
                DiagnosticCode("E_REALIZATION"),
                format!("structural realization failed: {detail}"),
                path,
                "inspect the selected realizer, constraints, policy, and materializer",
            ),
            ScheduleError::MissingMaterialization { binding } => Self::scaffold_with_hint(
                DiagnosticCode("E_MISSING_MATERIALIZATION"),
                format!("typed structural binding `{binding}` was not materialized"),
                path,
                "schedule typed structure through `schedule_with_realization` and return one validated plan for this binding",
            ),
            ScheduleError::DuplicateMaterializedBinding { binding } => Self::scaffold(
                DiagnosticCode("E_DUPLICATE_MATERIALIZATION"),
                format!("typed structural binding `{binding}` was materialized more than once"),
                path,
            ),
            ScheduleError::UnknownMaterializedBinding { binding } => Self::scaffold(
                DiagnosticCode("E_UNKNOWN_MATERIALIZATION"),
                format!("materialization references unknown typed binding `{binding}`"),
                path,
            ),
            ScheduleError::UnschedulableVoiceBody { voice, form } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_VOICE_BODY"),
                    format!("voice `{voice}` has an unschedulable body (form `{form}`)"),
                    path,
                );
                d.set_byte(find_voice_byte(voice, source), source);
                match *form {
                    "compose" => d.hints.push(
                        "a `>>` sequence appeared on the right-hand side of `|>`. \
                         `|>` binds loosely, so `a |> transform >> b` parses as \
                         `a |> (transform >> b)` and the transform slot receives a pattern \
                         compose instead of a transform. Add explicit parentheses: \
                         write `(a |> transform) >> b`, and/or wrap the full `>>` \
                         sequence before piping it through subsequent transforms, e.g. \
                         `((a >> b >> c) |> transform1 |> transform2)`."
                            .to_string(),
                    ),
                    "stack" => d.hints.push(
                        "a `||` stack appeared on the right-hand side of `|>`. \
                         Add parentheses: `(a |> transform) || b`, or wrap the full \
                         stack before piping: `((a || b) |> transform)`."
                            .to_string(),
                    ),
                    _ => d.hints.push(format!(
                        "the form `{form}` is not evaluated by the schedule layer; \
                         try wrapping it in a `let` or replacing it with a mini-string \
                         literal like \"60 62 64 65\"",
                    )),
                }
                d
            }
            ScheduleError::PatternSelection {
                voice,
                source: error,
            } => {
                let mut diagnostic = Self::scaffold_with_hint(
                    DiagnosticCode("E_PATTERN_SELECTION"),
                    format!("pattern `{voice}`: {error}"),
                    path,
                    "use a comparison for a boolean condition and add an unguarded `_` arm to cover other values",
                );
                diagnostic.set_byte(find_voice_byte(voice, source), source);
                diagnostic
            }
            ScheduleError::Mini {
                voice,
                source: mini_err,
            } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_MINI"),
                    format!("voice `{voice}`: mini-notation parse failed: {mini_err}"),
                    path,
                );
                // Token-level errors carry a byte within the mini
                // literal; resolve it to an absolute source offset by
                // adding the literal's start. Fall back to the voice
                // declaration when the literal cannot be located.
                let token_byte = match mini_err {
                    crate::mini::MiniError::UnknownToken { byte, .. }
                    | crate::mini::MiniError::UnresolvedHole { byte, .. }
                    | crate::mini::MiniError::EventConstruction { byte, .. } => Some(*byte),
                    _ => None,
                };
                let abs_byte = token_byte
                    .and_then(|tb| mini_literal_byte(voice, source).map(|lit| lit + tb))
                    .or_else(|| find_voice_byte(voice, source));
                d.set_byte(abs_byte, source);
                d.hints
                    .push("mini-notation uses Tidal-style syntax: `bd ~ [bd cp] sn*2`".to_string());
                if let crate::mini::MiniError::UnknownToken { token, .. } = mini_err {
                    let candidates: Vec<String> = crate::mini::tidal_drum_names()
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                    if let Some(close) = closest(token, &candidates) {
                        d.hints.push(format!("did you mean `{close}`?"));
                    }
                }
                d
            }
            ScheduleError::BadBpm { got } => Self::scaffold_with_hint(
                DiagnosticCode("E_BAD_BPM"),
                format!("`@bpm` requires a positive number, got `{got}`"),
                path,
                "e.g. `@bpm 120` or `@bpm 92.5`",
            ),
            ScheduleError::StructuralTransition { profile, detail } => Self::scaffold_with_hint(
                DiagnosticCode("E_STRUCTURAL_TRANSITION"),
                format!("structural transition `{profile}` failed: {detail}"),
                path,
                "bind every profile role exactly once with `transition(:profile, :role)`",
            ),
            ScheduleError::BadPpq { got } => Self::scaffold_with_hint(
                DiagnosticCode("E_BAD_PPQ"),
                format!("`@ppq` requires a positive integer, got `{got}`"),
                path,
                "the default is `@ppq 480`; common values are 96, 192, 480, 960",
            ),
            ScheduleError::BadSeed { got } => Self::scaffold_with_hint(
                DiagnosticCode("E_BAD_SEED"),
                format!("`@seed` requires a non-negative integer, got `{got}`"),
                path,
                "use a non-negative integer such as `@seed 42`",
            ),
            ScheduleError::BadMeter { got } => Self::scaffold_with_hint(
                DiagnosticCode("E_BAD_METER"),
                format!("`@meter` requires a positive representable meter, got `{got}`"),
                path,
                "use a simple meter such as `7/8` or additive meter such as `2+2+3/8`",
            ),
            ScheduleError::UnknownBinding { name, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_UNKNOWN_BINDING"),
                    format!("unbound identifier `{name}`"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, name, source), source);
                if let Some(prog) = program {
                    let candidates = binding_names(prog);
                    if let Some(close) = closest(name, &candidates) {
                        d.hints.push(format!("did you mean `{close}`?"));
                    } else if candidates.is_empty() {
                        d.hints
                            .push("no `let`-bindings are in scope yet".to_string());
                    }
                }
                d
            }
            ScheduleError::PatternTransformError {
                transform,
                detail,
                span,
            } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_TRANSFORM_APPLY"),
                    format!("transform `{transform}` failed: {detail}"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, transform, source), source);
                d.hints.push(format!(
                    "check the argument types and arity expected by `{transform}` \
                     (run `neume transforms show {transform}` to see its signature)",
                ));
                d
            }
            ScheduleError::UnknownTransform { name, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_UNKNOWN_TRANSFORM"),
                    format!("unknown transform `{name}`"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, name, source), source);
                let mut candidates: Vec<String> = KNOWN_TRANSFORMS
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect();
                if let Some(prog) = program {
                    candidates.extend(transform_names(prog));
                }
                if let Some(close) = closest(name, &candidates) {
                    d.hints.push(format!("did you mean `{close}`?"));
                } else {
                    d.hints
                        .push(format!("known transforms: {}", KNOWN_TRANSFORMS.join(", ")));
                }
                d
            }
            ScheduleError::UnknownFunction { name, span } => {
                let is_transform = KNOWN_TRANSFORMS.iter().any(|candidate| *candidate == name)
                    || neume_pattern_transform::default_registry()
                        .get(name)
                        .is_some();
                let title = if is_transform {
                    format!("`{name}` is a transform, not a pattern function")
                } else {
                    format!("unknown pattern function `{name}`")
                };
                let mut d = Self::scaffold(DiagnosticCode("E_UNKNOWN_FUNCTION"), title, path);
                d.set_byte(diagnostic_byte(*span, name, source), source);
                if is_transform {
                    // Issue 10: tell the user *how* to use a transform
                    // rather than dumping the pattern-function list.
                    d.hints.push(format!(
                        "apply it to a pattern with the pipe operator: `pat |> {name}(...)`, \
                         or wrap in a transform body: `transform my_transform = __in__ |> {name}(...)`",
                    ));
                } else {
                    let candidates: Vec<String> = KNOWN_FUNCTIONS
                        .iter()
                        .map(std::string::ToString::to_string)
                        .collect();
                    if let Some(close) = closest(name, &candidates) {
                        d.hints.push(format!("did you mean `{close}`?"));
                    } else {
                        d.hints
                            .push(format!("known functions: {}", KNOWN_FUNCTIONS.join(", ")));
                    }
                }
                d
            }
            ScheduleError::BadArg {
                func,
                expected,
                got,
            } => Self::scaffold_with_hint(
                DiagnosticCode("E_BAD_ARG"),
                format!("`{func}` expected {expected}, got `{got}`"),
                path,
                "check the argument's type and value range in `reference/composition-operators.md`",
            ),
            ScheduleError::Distribution { op, detail, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_DISTRIBUTION"),
                    format!("distribution `{op}` failed: {detail}"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, op, source), source);
                d.hints.push(
                    "use non-negative weights with positive total mass; `:in_field` requires \
                     exactly one active harmony declaration"
                        .to_owned(),
                );
                d
            }
            ScheduleError::Markov { name, detail, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_MARKOV"),
                    format!("markov `{name}` failed: {detail}"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, name, source), source);
                d.hints.push(
                    "declare the source voice before estimation, use an initial window at least as \
                     long as the chain order, and give every table row positive total weight"
                        .to_owned(),
                );
                d
            }
            ScheduleError::Sieve { op, detail, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_SIEVE"),
                    format!("sieve `{op}` failed: {detail}"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, op, source), source);
                d.hints.push(
                    "use positive moduli in residue classes such as `3@0`, and delimit Boolean \
                     combinations with the `sieve` keyword"
                        .to_owned(),
                );
                d
            }
            ScheduleError::Solve { detail } => Self::scaffold_with_hint(
                DiagnosticCode("E_SOLVE"),
                format!("solve expression failed: {detail}"),
                path,
                "use 1..=8 slots, `plan lex`, and declared constraints such as `all_different`",
            ),
            ScheduleError::GisWalk { walk, detail } => Self::scaffold_with_hint(
                DiagnosticCode("E_GIS_WALK"),
                format!("GIS walk `{walk}` failed: {detail}"),
                path,
                "dynamic recipe walks support wrap/free carriers; reflect and clamp require a typed projection",
            ),
            ScheduleError::InvalidModulation { name, detail } => Self::scaffold_with_hint(
                DiagnosticCode("E_MODULATION"),
                format!("modulation `{name}` failed: {detail}"),
                path,
                "LFO shapes are `sine`, `saw`, `triangle`, `square`, and `random`",
            ),
            ScheduleError::UnknownTuning { name, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_UNKNOWN_TUNING"),
                    format!("`@tuning {name}` is not a registered tuning table"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, name, source), source);
                d.hints
                    .push("run `neume tunings list` to see available tunings".into());
                d
            }
            ScheduleError::UnknownScale { name, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_UNKNOWN_SCALE"),
                    format!("`@scale {name}` is not a registered modal frame or pitch recipe"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, name, source), source);
                d.hints.push(
                    "run `neume recipes -a modal-frames list` to see directed modal frames".into(),
                );
                d
            }
            ScheduleError::UnknownRecipe { axis, recipe, span } => {
                let mut d = Self::scaffold(
                    DiagnosticCode("E_UNKNOWN_RECIPE"),
                    format!("`theory {axis} : {recipe}` -- recipe not in the `{axis}` registry"),
                    path,
                );
                d.set_byte(diagnostic_byte(*span, recipe, source), source);
                d.hints.push(format!(
                    "run `neume recipes -a {axis} list` to see every recipe registered for this axis",
                ));
                d
            }
            ScheduleError::ModulePushoutFailed { module, message } => Self::scaffold_with_hint(
                DiagnosticCode("E_MODULE_PUSHOUT"),
                format!("module `{module}` pushout failed: {message}"),
                path,
                "two parent modules share a sort/op with conflicting equations; \
                     remove one parent or reconcile the conflict by adding a `where` clause",
            ),
            ScheduleError::TheoryCheckFailed { message } => Self::scaffold_with_hint(
                DiagnosticCode("E_THEORY_CHECK"),
                format!("theory check failed: {message}"),
                path,
                "the program's theory has an internal inconsistency; \
                 inspect `theory ... : ...` declarations and `module ... extends ...` chains",
            ),
            ScheduleError::ParametricModule { module } => Self::scaffold_with_hint(
                DiagnosticCode("E_PARAMETRIC_MODULE"),
                format!("module `{module}` declares parameters that cannot be instantiated"),
                path,
                "the schedule layer lifts a module's body into the host scope but cannot bind \
                 module parameters; remove the parameter list, or supply the values inline as \
                 top-level `let` bindings",
            ),
            ScheduleError::InvalidTransformDeclaration {
                name,
                check,
                message,
            } => Self::scaffold_with_hint(
                DiagnosticCode("E_TRANSFORM_DECL"),
                format!("transform `{name}` fails `{check}`: {message}"),
                path,
                "long-form transform rules must keep every lhs variable recoverable \
                 via the rhs or the explicit `complement` list",
            ),
            ScheduleError::Internal { detail } => Self::scaffold(
                DiagnosticCode("E_INTERNAL"),
                format!("schedule: internal pipeline error: {detail}"),
                path,
            ),
        };
        // If a byte was set, derive the row/col + snippet now.
        d.refresh_location(source);
        d
    }

    fn scaffold(code: DiagnosticCode, message: String, path: &str) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message,
            path: path.to_owned(),
            byte: None,
            row: None,
            col: None,
            snippet: String::new(),
            caret_col: None,
            caret_len: 1,
            hints: Vec::new(),
        }
    }

    fn scaffold_with_hint(code: DiagnosticCode, message: String, path: &str, hint: &str) -> Self {
        let mut d = Self::scaffold(code, message, path);
        d.hints.push(hint.to_owned());
        d
    }

    fn set_byte(&mut self, byte: Option<usize>, source: &str) {
        self.byte = byte;
        self.refresh_location(source);
    }

    fn refresh_location(&mut self, source: &str) {
        let Some(byte) = self.byte else {
            return;
        };
        let (row, col, snippet, caret_col) = locate(byte, source);
        self.row = Some(row);
        self.col = Some(col);
        self.snippet = snippet;
        self.caret_col = Some(caret_col);
    }

    /// Render the diagnostic as a multi-line Rust-style string.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let level = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        out.push_str(&format!("{level}[{}]: {}\n", self.code.0, self.message));
        if let (Some(row), Some(col)) = (self.row, self.col) {
            out.push_str(&format!("  --> {}:{row}:{col}\n", self.path));
        } else if !self.path.is_empty() {
            out.push_str(&format!("  --> {}\n", self.path));
        }
        if let (Some(row), Some(caret)) = (self.row, self.caret_col) {
            let gutter_w = digit_width(row);
            out.push_str(&format!("{:>w$} |\n", "", w = gutter_w));
            out.push_str(&format!("{row:>w$} | {}\n", self.snippet, w = gutter_w));
            let pad = " ".repeat(caret.saturating_sub(1));
            let caret_str = "^".repeat(self.caret_len.max(1));
            out.push_str(&format!("{:>w$} | {pad}{caret_str}\n", "", w = gutter_w));
        }
        for hint in &self.hints {
            out.push_str(&format!("  = help: {hint}\n"));
        }
        out
    }
}

const KNOWN_TRANSFORMS: &[&str] = &[
    "transpose",
    "octave",
    "delay",
    "repeat",
    "channel",
    "humanize",
    "swing",
    "fade_in",
    "fade_out",
    "strip",
    "vinyl_drift",
    "accent",
    "ghost",
    "grace",
    "approach",
    "phrase",
    "noise",
    "push_pull",
    "velocity_arc",
    "transition",
];

const KNOWN_FUNCTIONS: &[&str] = &["rest", "mini", "random", "probability", "draw"];

fn binding_names(prog: &crate::ast::Program) -> Vec<String> {
    prog.statements
        .iter()
        .filter_map(|s| match s {
            crate::ast::Stmt::LetDecl { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn transform_names(prog: &crate::ast::Program) -> Vec<String> {
    prog.statements
        .iter()
        .filter_map(|s| match s {
            crate::ast::Stmt::TransformDecl { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn closest<'a>(target: &str, candidates: &'a [String]) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    let limit = (target.len() / 3).max(2);
    for c in candidates {
        let d = levenshtein(target, c);
        if d <= limit && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, c.as_str()));
        }
    }
    best.map(|(_, s)| s)
}

#[allow(clippy::needless_range_loop, clippy::bool_to_int_with_if)]
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut dp = vec![vec![0_usize; m + 1]; n + 1];
    for i in 0..=n {
        dp[i][0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[n][m]
}

fn locate(byte: usize, source: &str) -> (usize, usize, String, usize) {
    let mut row = 1_usize;
    let mut row_start = 0_usize;
    let bytes = source.as_bytes();
    let clamped = byte.min(bytes.len());
    for (i, b) in bytes.iter().enumerate().take(clamped) {
        if *b == b'\n' {
            row += 1;
            row_start = i + 1;
        }
    }
    let col = clamped - row_start + 1;
    let row_end = bytes
        .iter()
        .enumerate()
        .skip(row_start)
        .find(|(_, b)| **b == b'\n')
        .map_or(bytes.len(), |(i, _)| i);
    let snippet = String::from_utf8_lossy(&bytes[row_start..row_end])
        .trim_end_matches('\r')
        .to_string();
    (row, col, snippet, col)
}

fn digit_width(n: usize) -> usize {
    let mut n = n;
    let mut w = 1;
    while n >= 10 {
        n /= 10;
        w += 1;
    }
    w
}

fn trim_snippet(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 24 {
        let truncated: String = s.chars().take(24).collect();
        format!("{truncated}…")
    } else {
        s.to_string()
    }
}

/// Best-effort search for the byte at which `name` first appears as a
/// stand-alone identifier in `source`. Returns `None` when the name
/// is not found verbatim (an inlined expression may obscure it).
///
/// Skips `# line comments`, `/* block comments */`, and string
/// literals (`'...'`, `"..."`) so a substring match inside narrative
/// text doesn't shadow the real declaration (Issue 8 in the DSL
/// handoff: an `UnknownFunction("swing")` diagnostic landed on a
/// comment line containing the word "swing" instead of the
/// `transform shuffle = swing(...)` declaration).
fn diagnostic_byte(span: Option<Span>, name: &str, source: &str) -> Option<usize> {
    span.filter(|span| !span.is_empty())
        .map(|span| span.start as usize)
        .or_else(|| find_name_byte(name, source))
}

fn find_name_byte(name: &str, source: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    let bytes = source.as_bytes();
    let target = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Skip line comments: `# ... \n`.
        if bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Skip block comments: `/* ... */`.
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // Skip string literals: `"..."` and `'...'`. Escapes are
        // a `\` followed by any byte; we eat them as a pair.
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(bytes.len());
            continue;
        }
        if i + target.len() <= bytes.len() && &bytes[i..i + target.len()] == target {
            let before = if i == 0 { 0 } else { bytes[i - 1] };
            let after = bytes.get(i + target.len()).copied().unwrap_or(0);
            if !is_ident_char(before) && !is_ident_char(after) {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Locate `voice NAME` declarations specifically. Falls back to
/// [`find_name_byte`] if the `voice ... = ...` form isn't found.
fn find_voice_byte(voice: &str, source: &str) -> Option<usize> {
    let needle = format!("voice {voice}");
    source
        .find(&needle)
        .or_else(|| find_name_byte(voice, source))
}

/// Best-effort byte offset of the first character inside a voice's
/// mini-notation string literal: the voice declaration's start plus
/// the offset of the opening quote plus one. Returns `None` when the
/// voice or its literal cannot be located.
fn mini_literal_byte(voice: &str, source: &str) -> Option<usize> {
    let start = find_voice_byte(voice, source)?;
    let quote = source[start..].find('"')?;
    Some(start + quote + 1)
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_error_carries_row_col_and_snippet() {
        // Synthesise a SyntaxError directly so the test is
        // grammar-independent. Diagnostic must derive row/col +
        // snippet from the byte offset.
        let source = "voice v on drums = \"60\"\nbogus garbage here\n";
        let err = crate::walk::WalkError::SyntaxError {
            byte: source.find("bogus").unwrap(),
            snippet: "bogus".to_string(),
        };
        let d = Diagnostic::from_walk_error(&err, source, "scratch");
        assert_eq!(d.row, Some(2));
        assert_eq!(d.col, Some(1));
        let rendered = d.render();
        assert!(rendered.starts_with("error["), "{rendered}");
        assert!(rendered.contains("--> scratch:2:1"), "{rendered}");
    }

    #[test]
    fn unknown_mini_token_offers_did_you_mean_and_points_at_token() {
        let source = "voice v on drums = \"bdd ~ sn\"\n";
        let prog = crate::walk::parse(source).expect("parse");
        let err = crate::schedule::schedule(&prog).expect_err("should fail");
        assert!(
            matches!(
                &err,
                crate::schedule::ScheduleError::Mini {
                    source: crate::mini::MiniError::UnknownToken { token, .. },
                    ..
                } if token == "bdd"
            ),
            "{err:?}"
        );
        let d = Diagnostic::from_schedule_error(&err, Some(&prog), source, "scratch");
        let rendered = d.render();
        assert!(rendered.contains("unknown token `bdd`"), "{rendered}");
        assert!(rendered.contains("did you mean `bd`?"), "{rendered}");
        // The caret should land on the `bdd` token inside the literal.
        assert_eq!(d.byte, Some(source.find("bdd").unwrap()), "{rendered}");
    }

    #[test]
    fn unknown_transform_offers_did_you_mean() {
        let source = "voice v on drums = \"60 62\" |> humaize(5)\n";
        let prog = crate::walk::parse(source).expect("parse");
        let err = crate::schedule::schedule(&prog).expect_err("should fail");
        let d = Diagnostic::from_schedule_error(&err, Some(&prog), source, "scratch");
        let rendered = d.render();
        assert!(rendered.contains("humaize"), "{rendered}");
        assert!(rendered.contains("did you mean `humanize`"), "{rendered}");
    }

    #[test]
    fn unknown_function_offers_known_set() {
        let source = "voice v on drums = ramdom([\"60\"])\n";
        let prog = crate::walk::parse(source).expect("parse");
        let err = crate::schedule::schedule(&prog).expect_err("should fail");
        let d = Diagnostic::from_schedule_error(&err, Some(&prog), source, "scratch");
        let rendered = d.render();
        assert!(rendered.contains("did you mean `random`"), "{rendered}");
    }

    #[test]
    fn diagnostic_points_at_correct_occurrence() {
        let recipe = "completely_made_up";
        let source = "let completely_made_up = 1\ntheory pitch : completely_made_up\n";
        let prog = crate::walk::parse(source).expect("parse");
        let err = crate::schedule::schedule(&prog).expect_err("unknown recipe");
        let d = Diagnostic::from_schedule_error(&err, Some(&prog), source, "scratch");

        assert_eq!(d.byte, source.rfind(recipe));
        assert_ne!(d.byte, source.find(recipe));
        assert_eq!(d.row, Some(2));
        assert_eq!(d.col, Some("theory pitch : ".len() + 1));
    }

    #[test]
    fn levenshtein_basic() {
        // single deletion: humanize -> humaize
        assert_eq!(levenshtein("humanize", "humaize"), 1);
        // single substitution: random vs ramdom (n vs m)
        assert_eq!(levenshtein("random", "ramdom"), 1);
        // empty / non-empty
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", ""), 3);
        // independent transposition
        assert_eq!(levenshtein("kitten", "sitting"), 3);
    }
}
