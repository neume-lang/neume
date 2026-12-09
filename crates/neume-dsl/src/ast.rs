//! Abstract syntax tree for the neume DSL.
//!
//! Every discriminator value is a stable string tag so programs
//! round-trip identically through JSON.

use serde::{Deserialize, Serialize};

/// Half-open byte range `[start, end)` in the parsed source.
///
/// Source provenance is deliberately non-semantic: all spans compare equal so
/// derived AST equality continues to compare program structure rather than
/// source layout. Compare [`Self::start`] and [`Self::end`] directly when exact
/// provenance matters.
#[derive(Copy, Clone, Debug, Default, Serialize, Deserialize)]
pub struct Span {
    /// Inclusive start byte.
    pub start: u32,
    /// Exclusive end byte.
    pub end: u32,
}

impl Span {
    /// Construct a source span.
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    /// Whether this is the default span with no source provenance.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.end <= self.start
    }
}

impl PartialEq for Span {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for Span {}

/// One whole `.neu` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    /// Top-level statements in source order.
    pub statements: Vec<Stmt>,
}

/// `key=value` argument to a call expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KwArg {
    /// Argument name.
    pub key: String,
    /// Argument expression.
    pub value: Expr,
}

/// Exact package import used by the generic compiler.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageUse {
    /// Exact source range of the declaration.
    #[serde(skip)]
    pub span: Span,
    /// Reverse-domain package id components.
    pub package: Vec<String>,
    /// Local qualifier. Empty means the final package-id component.
    #[serde(default)]
    pub alias: String,
    /// Explicitly unqualified component names.
    #[serde(default)]
    pub exposing: Vec<String>,
}

/// Generic source type used by signatures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeExpr {
    /// Exact source range of the type.
    #[serde(skip)]
    pub span: Span,
    /// Local or package-qualified type constructor.
    pub path: Vec<String>,
    /// Type parameters in source order.
    #[serde(default)]
    pub arguments: Vec<TypeExpr>,
    /// Record fields and optional row variable for a record type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowType>,
    /// Alternatives and optional row variable for a variant type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<Box<RowType>>,
    /// Latent effects on a callable type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<Box<EffectRowAnnotation>>,
}

/// Written effects on a function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectRowAnnotation {
    /// Explicitly named effect instances.
    pub instances: Vec<String>,
    /// Remainder of an open row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<EffectTailAnnotation>,
}

/// A named effect row remainder and its exclusions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectTailAnnotation {
    /// Name scoped to the function signature.
    pub name: String,
    /// Effect instances that must be absent from this remainder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lacks: Vec<String>,
}

/// Source spelling of a record row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowType {
    /// Declared fields in source order.
    pub fields: Vec<TypedMember>,
    /// Name of the remaining fields in an open row.
    pub tail: Option<String>,
}

/// A labelled field or a member of a module signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedMember {
    /// Field or member name.
    pub name: String,
    /// Required type.
    pub annotation: TypeExpr,
}

/// One parameter of a generic top-level value definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueParam {
    /// Parameter name.
    pub name: String,
    /// Optional declared type.
    #[serde(default)]
    pub annotation: Option<TypeExpr>,
}

/// One output binding in a registry-driven role expansion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleVoiceBinding {
    /// Role name resolved through the selected `RoleScheme`.
    pub role: String,
    /// Generated voice name.
    pub voice: String,
    /// Destination bus.
    pub bus: String,
}

/// A scalar attribute value carried by `BusDecl` attribute entries.
///
/// Mirrors the JSON-value carrier with the four scalar
/// shapes the walker actually emits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AttrValue {
    /// Integer attribute.
    Integer(i64),
    /// Floating-point attribute.
    Float(f64),
    /// String-quoted attribute (quotes already stripped).
    String(String),
    /// Bare identifier or fall-through token.
    Bare(String),
}

/// One `key=value` attribute entry on a `BusDecl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttrEntry {
    /// Attribute name.
    pub key: String,
    /// Attribute scalar.
    pub value: AttrValue,
}

/// A bus target: where a bus's events land. The `kind` field uses
/// [`neume_bus::PortKind`], the same typed-port machinery as the
/// wiring-diagram operad. Every call site uses `PortKind` directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusTarget {
    /// Target discriminator (typed port kind).
    pub kind: neume_bus::PortKind,
    /// Target value: profile name, OSC address, CV pin, MIDI port,
    /// synth preset, or plugin path (for `Vst3`/`Clap`).
    pub value: String,
    /// Plugin selector. Only meaningful for `Vst3` and `Clap`; carries
    /// the plugin name (VST3) or plugin id (CLAP) when the user picked
    /// a specific entry from a multi-plugin factory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Preset to load after activation. Only meaningful for `Vst3` and
    /// `Clap`; for VST3 this is a path to a `.vstpreset` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

/// One named stroke override in a configured percussion kit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitStroke {
    /// Existing mini-notation stroke name.
    pub name: String,
    /// Built-in individual drum preset.
    pub preset: String,
}

/// Body of a `bus` declaration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form")]
pub enum BusBody {
    /// `bus name : <bus_target>`.
    #[serde(rename = "target")]
    Target(BusTarget),
    /// Built-in percussion with named stroke overrides.
    #[serde(rename = "kit")]
    Kit {
        /// Overrides in source order.
        strokes: Vec<KitStroke>,
    },
    /// `bus name = <expr>` (projection through another bus / chain).
    #[serde(rename = "projection")]
    Projection(Expr),
}

/// Time-unit of a `section` range.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionUnit {
    /// `bars RANGE`.
    Bars,
    /// `cycles RANGE`.
    Cycles,
    /// `gongans RANGE`.
    Gongans,
    /// `free` (no range).
    Free,
}

/// Voice clause on a section: explicit list, every declared voice
/// (`voices all`), or nothing said at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind")]
pub enum SectionVoices {
    /// `voices` clause absent.
    #[serde(rename = "unspecified")]
    #[default]
    Unspecified,
    /// `voices all`.
    #[serde(rename = "all")]
    All,
    /// `voices [a, b, c]`.
    #[serde(rename = "named")]
    Named {
        /// Voice identifiers in source order.
        names: Vec<String>,
    },
}

/// Theory-axis override on a section: `theory <axis> : <expr>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionTheoryOverride {
    /// Axis identifier being overridden.
    pub axis: String,
    /// Override value expression.
    pub value: Expr,
}

/// Half-open `[start, end)` bar range used by `SectionDecl`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BarRange {
    /// First bar (inclusive).
    pub start: i64,
    /// One past the last bar (exclusive).
    pub end: i64,
}

/// Selector for a `zoom` or `at` block.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "selector")]
pub enum ZoomSelector {
    /// `section 'name'`.
    #[serde(rename = "section")]
    Section {
        /// Quoted section name.
        name: String,
    },
    /// `voice <name> [at <inner>]`.
    #[serde(rename = "voice")]
    Voice {
        /// Voice name (string-quoted or bare identifier).
        name: String,
        /// Optional inner selector for nested zoom.
        #[serde(default)]
        inner: Option<Box<ZoomSelector>>,
    },
    /// `phrase 'name'`.
    #[serde(rename = "phrase")]
    Phrase {
        /// Quoted phrase name.
        name: String,
    },
    /// `tick start..end`.
    #[serde(rename = "tick")]
    Tick {
        /// Tick range.
        range: BarRange,
    },
    /// `cycle start..end`.
    #[serde(rename = "cycle")]
    Cycle {
        /// Cycle range.
        range: BarRange,
    },
}

/// The expression union.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form")]
pub enum Expr {
    /// A function value with lexical captures.
    #[serde(rename = "lambda")]
    Lambda {
        /// Source range.
        #[serde(skip)]
        span: Span,
        /// Parameters in call order.
        params: Vec<ValueParam>,
        /// Function body.
        body: Box<Expr>,
    },
    /// Application of an expression that evaluates to a function.
    #[serde(rename = "invoke")]
    Invoke {
        /// Source range.
        #[serde(skip)]
        span: Span,
        /// Function expression.
        callee: Box<Expr>,
        /// Positional arguments.
        args: Vec<Expr>,
    },
    /// A tagged value with an optional payload.
    #[serde(rename = "variant")]
    Variant {
        /// Source range.
        #[serde(skip)]
        span: Span,
        /// Tag, without the colon.
        label: String,
        /// Payload expression, omitted for a unit alternative.
        payload: Option<Box<Expr>>,
    },
    /// Local binding of record fields or tuple elements.
    #[serde(rename = "destructure")]
    Destructure {
        /// Source range.
        #[serde(skip)]
        span: Span,
        /// Shape and names to bind.
        pat: MatchPattern,
        /// Source value, evaluated once.
        value: Box<Expr>,
        /// Expression evaluated with the names in scope.
        body: Box<Expr>,
    },
    /// Introduce a fresh effect instance for the body of an expression.
    #[serde(rename = "with_instance")]
    WithInstance {
        /// Source range.
        #[serde(skip)]
        span: Span,
        /// Local spelling of the fresh instance.
        name: String,
        /// Top-level effect whose operations the instance supports.
        interface: String,
        /// Expression evaluated with the local instance in scope.
        body: Box<Expr>,
    },
    /// A named blank in a draft expression.
    #[serde(rename = "hole")]
    Hole {
        /// Exact token range, including an explicit annotation.
        #[serde(skip)]
        span: Span,
        /// Name written after `?`.
        name: String,
        /// Annotation when the surrounding position supplies no type.
        annotation: Option<TypeExpr>,
    },
    /// `C4`, `Eb5`, etc.
    #[serde(rename = "pitch")]
    PitchAtom {
        /// MIDI note number.
        midi: i32,
        /// Source spelling preserved for diagnostics and unparse.
        #[serde(default)]
        original: String,
    },
    /// Integer or float literal, optionally suffixed with a unit
    /// (`200ms`, `8hz`, `20cents`, `4dB`, ...). The unit is opaque
    /// at the syntax level; downstream interpreters give it meaning.
    #[serde(rename = "number")]
    Number {
        /// Numeric value.
        value: f64,
        /// `true` if the source spelling carried a decimal point.
        #[serde(default)]
        is_float: bool,
        /// Unit suffix, empty when absent.
        #[serde(default)]
        unit: String,
    },
    /// `numerator/denominator`.
    #[serde(rename = "fraction")]
    Fraction {
        /// Numerator.
        numerator: i64,
        /// Denominator.
        denominator: i64,
    },
    /// `:keyword` enum-like option.
    #[serde(rename = "symbol")]
    Symbol {
        /// Symbol name (no leading colon).
        name: String,
    },
    /// `"bd ~ [bd cp] sn"` Tidal-style mini-notation literal.
    #[serde(rename = "mini")]
    MiniString {
        /// Mini-notation source (quotes stripped).
        source: String,
    },
    /// `solve { slots N of '?d'; where [all_different]; plan lex; seed S }`.
    #[serde(rename = "solve")]
    Solve {
        /// Number of event slots to realize.
        slots: u32,
        /// Typed hole placed in each slot.
        hole: SolveHole,
        /// Constraint names in source order.
        #[serde(default)]
        constraints: Vec<String>,
        /// Search-plan identifier.
        plan: String,
        /// Deterministic solution-selection seed.
        seed: u64,
        /// Optional shared analysis objective and optimization interpreter.
        #[serde(default)]
        objective: Option<Box<crate::objective_solve::ObjectiveSolveSpec>>,
        /// Optional bounded live-search activation.
        #[serde(default)]
        live: Option<SolveLiveSpec>,
    },
    /// `solve chain { level skeleton: ...; level surface: ... }`.
    #[serde(rename = "solve_chain")]
    SolveChain {
        /// Ordered coarse-to-fine refinement levels.
        levels: Vec<SolveChainLevel>,
    },
    /// `walk name over :space from N step { delta: weight, ... } ...`.
    #[serde(rename = "gis_walk")]
    GisWalk {
        /// Source-level walk name used in deterministic seed derivation.
        name: String,
        /// Pitch-GIS recipe name.
        space: String,
        /// Initial scalar or free-abelian coordinate value.
        start: GisWalkValue,
        /// Typed steps paired with positive exact weights.
        steps: Vec<(GisWalkValue, u64)>,
        /// Optional ordered boundary request.
        boundary: Option<GisWalkBoundary>,
        /// Event step as `(numerator, denominator)` whole notes.
        every: (u32, u32),
    },
    /// `'plain text'`.
    #[serde(rename = "string")]
    StringLit {
        /// Literal value (quotes stripped).
        value: String,
    },
    /// Bare identifier reference.
    #[serde(rename = "ident")]
    Identifier {
        /// Source range of the identifier.
        #[serde(skip)]
        span: Span,
        /// Identifier text.
        name: String,
    },
    /// `left |> right` transform application.
    #[serde(rename = "pipe")]
    Pipe {
        /// Source range of the transform application.
        #[serde(skip)]
        span: Span,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// `left >> right` sequential composition.
    #[serde(rename = "compose")]
    Compose {
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// `left || right` parallel composition.
    #[serde(rename = "stack")]
    Stack {
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// Numeric or arithmetic binary op.
    #[serde(rename = "binop")]
    BinOp {
        /// Operator literal: `+`, `-`, `*`, `/`.
        op: String,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// Unary prefix expression.
    #[serde(rename = "unary")]
    Unary {
        /// Operator literal (`-`, `!`).
        op: String,
        /// Operand.
        operand: Box<Expr>,
    },
    /// `f(arg1, key=arg2, ...)`.
    #[serde(rename = "call")]
    Call {
        /// Source range of the call expression.
        #[serde(skip)]
        span: Span,
        /// Function-name token.
        func: String,
        /// Positional arguments in source order.
        #[serde(default)]
        args: Vec<Expr>,
        /// Keyword arguments in source order.
        #[serde(default)]
        kwargs: Vec<KwArg>,
    },
    /// `obj.field`.
    #[serde(rename = "field")]
    FieldAccess {
        /// Receiver.
        obj: Box<Expr>,
        /// Field name.
        field_name: String,
    },
    /// `obj[index]`.
    #[serde(rename = "index")]
    Index {
        /// Receiver.
        obj: Box<Expr>,
        /// Index expression.
        index: Box<Expr>,
    },
    /// `[a, b, c]`.
    #[serde(rename = "list")]
    ListExpr {
        /// Items in source order.
        #[serde(default)]
        items: Vec<Expr>,
    },
    /// `(a, b, c)` tuple, two or more elements.
    #[serde(rename = "tuple")]
    TupleExpr {
        /// Tuple components in source order.
        items: Vec<Expr>,
    },
    /// `a.b.c` qualified identifier path.
    #[serde(rename = "qualified")]
    QualifiedIdent {
        /// Source range of the qualified identifier.
        #[serde(skip)]
        span: Span,
        /// Path components in source order; always at least two.
        parts: Vec<String>,
    },
    /// `if cond then a else b`.
    #[serde(rename = "if")]
    If {
        /// Condition expression.
        cond: Box<Expr>,
        /// Then-branch expression.
        then: Box<Expr>,
        /// Else-branch expression.
        otherwise: Box<Expr>,
    },
    /// `let name = value in body`.
    #[serde(rename = "let_in")]
    Let {
        /// Bound name.
        name: String,
        /// Right-hand value.
        value: Box<Expr>,
        /// Body the binding is in scope for.
        body: Box<Expr>,
    },
    /// `match scrutinee with cases end`.
    #[serde(rename = "match")]
    Match {
        /// Scrutinee.
        scrutinee: Box<Expr>,
        /// One arm per source case.
        cases: Vec<MatchCase>,
    },
    /// `do { stmts } end`.
    #[serde(rename = "do")]
    Do {
        /// Body statements in source order.
        body: Vec<DoStmt>,
    },
    /// `quote ref into transform`.
    #[serde(rename = "quote")]
    Quote {
        /// Qualified-ident path being quoted.
        path: Vec<String>,
        /// PatternTransform applied to the quote.
        transform: Box<Expr>,
    },
    /// `expr at <selector>`.
    #[serde(rename = "at")]
    At {
        /// Inner expression being focused.
        inner: Box<Expr>,
        /// Zoom selector controlling the focus.
        range: ZoomSelector,
    },
    /// `perform op(arg1, arg2, ...)`.
    #[serde(rename = "perform")]
    Perform {
        /// Operation name, qualified by its instance for checked effects.
        op: String,
        /// Arguments in source order.
        #[serde(default)]
        args: Vec<Expr>,
    },
    /// `branch :tag body`.
    #[serde(rename = "branch")]
    Branch {
        /// Branch tag (the `:tag` symbol body).
        tag: String,
        /// Body expression.
        body: Box<Expr>,
    },
    /// `commit :tag`.
    #[serde(rename = "commit")]
    Commit {
        /// Commit tag.
        tag: String,
    },
    /// `arc [items] curve :curve` (album-level structural arc).
    #[serde(rename = "arc")]
    Arc {
        /// Items composed along the arc, in source order.
        items: Vec<Expr>,
        /// Curve identifier (e.g. `:sunset`, `:rising`).
        curve: String,
    },
    /// `automate :curve from FROM to TO over SPAN UNIT`. Denotes a
    /// parameter-curve `ControlSignal` between two endpoints over the
    /// given span (e.g. `automate :exp from 200 to 6000 over 8 bars`).
    #[serde(rename = "automate")]
    Automate {
        /// Curve identifier (`:exp`, `:linear`, `:bezier`, ...).
        curve: String,
        /// Starting value.
        from: Box<Expr>,
        /// Ending value.
        to: Box<Expr>,
        /// Span quantity (e.g. `8` for `8 bars`).
        span: Box<Expr>,
        /// Span unit identifier (e.g. `bars`, `beats`, `ms`).
        unit: String,
    },
    /// `loop forever EXPR` (coinductive: infinite unfold).
    #[serde(rename = "loop")]
    LoopForever {
        /// Body expression, repeatedly yielded.
        body: Box<Expr>,
    },
    /// `cycle EXPR` (lazy infinite repetition of `body`).
    #[serde(rename = "cycle")]
    Cycle {
        /// Body expression repeated each iteration.
        body: Box<Expr>,
    },
    /// `weighted_choice [(p1, x1), (p2, x2), ...]` (probabilistic
    /// selection; semantics in the Probabilistic sub-Theory).
    #[serde(rename = "weighted_choice")]
    WeightedChoice {
        /// Source range of the stochastic draw site.
        #[serde(skip)]
        span: Span,
        /// Optional edit-stable draw-site label.
        #[serde(default)]
        label: Option<String>,
        /// Items, expected to be `(weight, value)` tuples.
        items: Vec<Expr>,
    },
    /// `seed :label do ...` rebases stochastic draws in `body`.
    #[serde(rename = "seed")]
    Seed {
        /// Edit-stable subtree label.
        label: String,
        /// Expression evaluated beneath the rebased path.
        body: Box<Expr>,
    },
    /// `Name { field = value, ... }` record constructor.
    #[serde(rename = "record")]
    RecordExpr {
        /// Source range of the record constructor.
        #[serde(skip)]
        span: Span,
        /// Record type name (dotted path joined with `.`).
        name: Vec<String>,
        /// Field assignments, in source order.
        fields: Vec<KwArg>,
    },
}

/// Typed unknown accepted by a [`Expr::Solve`] or refinement-chain template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolveHole {
    /// `?`: a concrete MIDI-pitch variable.
    Pitch,
    /// `?d`: a harmonic-field pitch variable.
    Degree,
}

/// Runtime activation attached to a finite `solve` expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolveLiveSpec {
    /// Number of bars kept ahead of the audible commit frontier.
    pub horizon_bars: u32,
}

/// Boundary request on a source-level GIS walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GisWalkBoundaryKind {
    /// Reflect at both inclusive endpoints.
    Reflect,
    /// Clamp to the nearest inclusive endpoint.
    Clamp,
}

/// Inclusive endpoints and policy for a source-level GIS walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GisWalkBoundary {
    /// Inclusive lower endpoint.
    pub lower: i64,
    /// Inclusive upper endpoint.
    pub upper: i64,
    /// Ordered projection policy.
    pub kind: GisWalkBoundaryKind,
}

/// A scalar equal-division value or a free-abelian coordinate vector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum GisWalkValue {
    /// Signed scalar pitch or interval.
    Scalar(i64),
    /// Signed basis coordinates for a free-abelian recipe.
    Coordinates(Vec<i64>),
}

/// One coarse-to-fine level in a `solve chain` expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolveChainLevel {
    /// Source-level name retained for diagnostics and generated pattern names.
    pub name: String,
    /// Explicit root template or per-parent elaboration.
    pub template: SolveChainTemplate,
    /// Constraint spellings in source order.
    #[serde(default)]
    pub constraints: Vec<String>,
    /// Search-plan identifier.
    pub plan: String,
}

/// Template source written by a `solve chain` level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form")]
pub enum SolveChainTemplate {
    /// `slots N of '?d'`.
    #[serde(rename = "slots")]
    Slots {
        /// Number of event slots.
        slots: u32,
        /// Typed hole placed in every slot.
        hole: SolveHole,
    },
    /// `elaborate each A..B`.
    #[serde(rename = "elaborate")]
    ElaborateEach {
        /// Minimum positive child arity.
        arity_start: u16,
        /// Maximum positive child arity.
        arity_end: u16,
    },
}

impl Expr {
    /// Source range for expression variants that carry identifier provenance.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        match self {
            Self::Identifier { span, .. }
            | Self::Lambda { span, .. }
            | Self::Invoke { span, .. }
            | Self::Variant { span, .. }
            | Self::Destructure { span, .. }
            | Self::WithInstance { span, .. }
            | Self::Hole { span, .. }
            | Self::Pipe { span, .. }
            | Self::Call { span, .. }
            | Self::WeightedChoice { span, .. }
            | Self::QualifiedIdent { span, .. }
            | Self::RecordExpr { span, .. } => Some(*span),
            _ => None,
        }
    }
}

/// One arm of an indented `match ... with` expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchCase {
    /// The pattern that drives the arm.
    pub pat: MatchPattern,
    /// Optional boolean condition evaluated after the pattern binds its names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Expr>,
    /// The arm body that runs when the pattern matches and the guard passes.
    pub body: Expr,
}

/// Short or long form of a `transform` declaration body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form")]
pub enum TransformBody {
    /// `transform name = expr`.
    #[serde(rename = "short")]
    Short {
        /// Body expression.
        expr: Expr,
    },
    /// `transform name : source -> target [where rules ...] [complement
    /// names...] end`.
    #[serde(rename = "long")]
    Long {
        /// Source sort identifier.
        source: String,
        /// Target sort identifier.
        target: String,
        /// `lhs |-> rhs` rewrite rules, in source order.
        #[serde(default)]
        rules: Vec<TransformRule>,
        /// Complement field identifiers, in source order.
        #[serde(default)]
        complement: Vec<String>,
    },
}

/// One rewrite rule inside a long-form transform body: `lhs |-> rhs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformRule {
    /// Pattern matched on the source side.
    pub lhs: Expr,
    /// Image expressed on the target side.
    pub rhs: Expr,
}

/// One parameter on a parametric module: `name [: sort] [= default]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleParam {
    /// Parameter name.
    pub name: String,
    /// Sort identifier (e.g. `Pitch`, `Tempo`), empty when omitted.
    #[serde(default)]
    pub sort: String,
    /// Default-value expression, `None` when omitted.
    #[serde(default)]
    pub default: Option<Expr>,
}

/// `state name = expr` clause inside an `improv` declaration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImprovState {
    /// State variable name.
    pub name: String,
    /// Initial value expression.
    pub value: Expr,
}

/// One clause of an algebraic-effect `handler do ... end` block:
/// `op(params,...) -> body`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandlerClause {
    /// Effect operation name.
    pub op: String,
    /// Bound parameter names, in source order.
    #[serde(default)]
    pub params: Vec<String>,
    /// Body expression evaluated when `op` is performed.
    pub body: Expr,
}

/// A match pattern shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "pat")]
pub enum MatchPattern {
    /// Pick fields by label. Additional fields are ignored.
    #[serde(rename = "record")]
    Record {
        /// Selected fields and their subpatterns.
        fields: Vec<PatternField>,
    },
    /// Fixed-length tuple destructuring.
    #[serde(rename = "tuple")]
    Tuple {
        /// Element patterns in order.
        items: Vec<MatchPattern>,
    },
    /// Match one labelled alternative and unpack its payload.
    #[serde(rename = "variant")]
    Variant {
        /// Tag, without the colon.
        label: String,
        /// Pattern applied to the payload.
        payload: Box<MatchPattern>,
    },
    /// Bare identifier binding.
    #[serde(rename = "ident")]
    Identifier {
        /// Bound name.
        name: String,
    },
    /// `:tag` symbol.
    #[serde(rename = "symbol")]
    Symbol {
        /// Symbol body (no leading colon).
        name: String,
    },
    /// Integer literal pattern.
    #[serde(rename = "integer")]
    Integer {
        /// Literal value.
        value: i64,
    },
    /// String literal pattern (quotes stripped).
    #[serde(rename = "string")]
    StringLit {
        /// Literal value.
        value: String,
    },
    /// `_` wildcard.
    #[serde(rename = "wildcard")]
    Wildcard,
}

/// A field selected by a record pattern.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternField {
    /// Field label.
    pub name: String,
    /// Pattern applied to the field value.
    pub pat: MatchPattern,
}

/// One step inside a `do { ... } end` block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do")]
pub enum DoStmt {
    /// `let name = value`.
    #[serde(rename = "let")]
    Let {
        /// Bound name.
        name: String,
        /// Right-hand value.
        value: Expr,
    },
    /// `yield value`.
    #[serde(rename = "yield")]
    Yield {
        /// Value yielded into the do-block's stream.
        value: Expr,
    },
    /// Bare expression executed for its effect.
    #[serde(rename = "expr")]
    Expr {
        /// The bare expression.
        value: Expr,
    },
}

/// The top-level statement union.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stmt")]
pub enum Stmt {
    /// `@bpm 128`, `@key C`.
    #[serde(rename = "directive")]
    Directive {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Directive name (always begins with `@`).
        name: String,
        /// Directive value expression.
        value: Expr,
    },
    /// `@click on|off [accent=on|off] [on=BEAT] [volume=DB]
    /// [frequency=HZ] [accent_frequency=HZ]`.
    ///
    /// Sets the global metronome state. Per-section overrides live on
    /// `SectionDecl::click`.
    #[serde(rename = "click")]
    ClickDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// `true` when `@click on`.
        enabled: bool,
        /// Beat index inside a bar (1-based) that receives the accent
        /// click. Default `1`.
        accent_on: u32,
        /// Click volume in dB. Default `-12.0`.
        volume_db: f32,
        /// Regular-click sine frequency in Hz. Default `1000.0`.
        frequency_hz: f32,
        /// Accent-click sine frequency in Hz. Default `1500.0`.
        accent_frequency_hz: f32,
    },
    /// `@count-in <N> bars`.
    #[serde(rename = "count_in")]
    CountInDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Number of bars to count in before the transport unfreezes.
        bars: u32,
    },
    /// `theory pitch : 12-TET`.
    #[serde(rename = "theory")]
    TheoryDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Axis name.
        axis: String,
        /// Right-hand recipe expression.
        value: Expr,
    },
    /// `bus drums @ ch=10 : device 'Elektron/Digitakt'`.
    #[serde(rename = "bus")]
    BusDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Bus identifier.
        name: String,
        /// `:` target or `=` projection body.
        body: BusBody,
        /// Attribute entries in source order.
        #[serde(default)]
        attrs: Vec<AttrEntry>,
    },
    /// `instrument name = synth :preset` or
    /// `percussion name = kit :preset`.
    #[serde(rename = "instrument")]
    InstrumentDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Instrument identifier, also used as its bus name.
        name: String,
        /// Synth target selected by the declaration.
        target: BusTarget,
        /// Whether the target uses the percussion channel and stroke vocabulary.
        percussion: bool,
    },
    /// `voice kick on drums = "bd ~" |> humanize`.
    #[serde(rename = "voice")]
    VoiceDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Voice identifier.
        name: String,
        /// Bus the voice plays on.
        bus: String,
        /// Voice body expression.
        body: Expr,
    },
    /// `voice lead with synth :pluck = EXPR`.
    #[serde(rename = "inline_voice")]
    InlineVoiceDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Voice identifier.
        name: String,
        /// Inline synth or percussion target.
        target: BusTarget,
        /// Whether the target uses the percussion channel.
        percussion: bool,
        /// Voice body.
        body: Expr,
    },
    /// Expand one expression through every explicitly routed role of a
    /// registered `RoleScheme`.
    #[serde(rename = "role_voices")]
    RoleVoicesDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Shared source pattern.
        source: Expr,
        /// Registered role-scheme name.
        scheme: String,
        /// Role-to-voice/bus mappings.
        bindings: Vec<RoleVoiceBinding>,
    },
    /// `loop 'name' [voices (all | [..])]`. Session-view counterpart
    /// to `SectionDecl`: the named cell loops on launch until
    /// `stop_track` clears it. No bar range.
    #[serde(rename = "loop")]
    LoopDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Loop identifier (quotes stripped).
        name: String,
        /// Selected voices, or all of them, or none specified.
        #[serde(default)]
        voices: SectionVoices,
    },
    /// `section 'A' (bars|cycles|gongans RANGE | free)
    /// [voices (all | [..])] [strategy id] [scene id] [intensity expr]
    /// [theory id : expr]`.
    #[serde(rename = "section")]
    SectionDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Section identifier (quotes stripped).
        name: String,
        /// Which time-unit the range counts in, or `Free`.
        unit: SectionUnit,
        /// Range in the chosen unit; `None` when `unit == Free`.
        #[serde(default)]
        range: Option<BarRange>,
        /// Selected voices, or all of them, or none specified.
        #[serde(default)]
        voices: SectionVoices,
        /// Strategy identifier; empty when omitted.
        #[serde(default)]
        strategy: String,
        /// Scene identifier; empty when omitted.
        #[serde(default)]
        scene: String,
        /// Intensity expression; `None` when omitted.
        #[serde(default)]
        intensity: Option<Expr>,
        /// Theory override (axis name + value expression) when present.
        #[serde(default)]
        theory_override: Option<SectionTheoryOverride>,
        /// Per-section click override: `Some(true)` forces the click on,
        /// `Some(false)` forces it off, `None` follows the global
        /// `@click` default.
        #[serde(default)]
        click: Option<bool>,
    },
    /// `improv kernel <kind> on <voices,...> [opts] [seed expr]
    /// [state name = expr ...] [handler do op(...) -> body ... end]`.
    #[serde(rename = "improv")]
    ImprovDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Kernel kind.
        kind: String,
        /// One or more target voice identifiers.
        voices: Vec<String>,
        /// Option keyword arguments.
        #[serde(default)]
        options: Vec<KwArg>,
        /// Optional seed expression.
        #[serde(default)]
        seed: Option<Expr>,
        /// `state name = expr` declarations, in source order.
        #[serde(default)]
        state: Vec<ImprovState>,
        /// Effect-handler clauses, empty when no `handler do` block.
        #[serde(default)]
        handler: Vec<HandlerClause>,
    },
    /// `transform name = expr`.
    #[serde(rename = "transform")]
    TransformDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// PatternTransform name.
        name: String,
        /// Short or long form.
        body: TransformBody,
    },
    /// `let name = expr`.
    #[serde(rename = "let")]
    LetDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Bound name.
        name: String,
        /// Right-hand expression.
        value: Expr,
    },
    /// `use org.example.package as local exposing [constructor, invert]`.
    #[serde(rename = "use")]
    UseDecl(PackageUse),
    /// `name : Package.Type[Argument]`.
    #[serde(rename = "type_signature")]
    TypeSignatureDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Declared local name.
        name: String,
        /// Declared type.
        annotation: TypeExpr,
        /// Optional explicit set of authored effect instances.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Vec<String>>,
        /// Remainder of an open effect row.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect_tail: Option<EffectTailAnnotation>,
    },
    /// Declare one operation of a named checked effect instance.
    #[serde(rename = "effect")]
    EffectDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Instance named in effect rows.
        instance: String,
        /// Operation within the instance.
        operation: String,
        /// Positional parameter types.
        parameters: Vec<TypeExpr>,
        /// Value supplied to the suspended computation.
        result: TypeExpr,
        /// Optional top-level function run at the request site.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elaborator: Option<String>,
    },
    /// Declare two observations that should agree under an effect handler.
    #[serde(rename = "effect_law")]
    EffectLawDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Effect whose behavior is specified.
        instance: String,
        /// Name of the law within the effect.
        name: String,
        /// First observation function.
        left: String,
        /// Second observation function.
        right: String,
    },
    /// Check an effect law over finite inputs during preparation.
    #[serde(rename = "handler_law_check")]
    HandlerLawCheck {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Effect specified by the law.
        instance: String,
        /// Law within that effect.
        name: String,
        /// Handler, stack, or pure handler factory.
        handler: String,
        /// One finite domain per observation parameter.
        domains: Vec<Expr>,
    },
    /// Check the three asymmetric lens laws over finite inputs during preparation.
    #[serde(rename = "lens_law_check")]
    LensLawCheck {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Named lens being checked.
        name: String,
        /// Finite collection of whole values.
        wholes: Expr,
        /// Finite collection of replacement values.
        parts: Expr,
    },
    /// `name(parameters) = expression` or `name = expression`.
    #[serde(rename = "value")]
    ValueDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Bound local name.
        name: String,
        /// Function parameters, empty for an ordinary value.
        #[serde(default)]
        params: Vec<ValueParam>,
        /// Right-hand expression.
        value: Expr,
    },
    /// `import 'src' [as alias]`.
    #[serde(rename = "import")]
    ImportDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Import source (quotes stripped).
        source: String,
        /// Optional alias; empty when omitted.
        #[serde(default)]
        alias: String,
    },
    /// `export name1, name2`.
    #[serde(rename = "export")]
    ExportDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Exported names in source order.
        names: Vec<String>,
    },
    /// `module name [extends a, b] [exports x, y] body end`.
    #[serde(rename = "module")]
    ModuleDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Module name.
        name: String,
        /// Module parameters, in source order. Empty when the module
        /// header carries no parameter list.
        #[serde(default)]
        params: Vec<ModuleParam>,
        /// When present, this module is checked and accessed by qualification.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        /// Names of modules this one extends.
        #[serde(default)]
        extends: Vec<String>,
        /// Names this module re-exports.
        #[serde(default)]
        exports: Vec<String>,
        /// Body statements.
        body: Vec<Stmt>,
    },
    /// `signature Name where` followed by required member types.
    #[serde(rename = "module_signature")]
    ModuleSignatureDecl {
        /// Signature declaration range.
        #[serde(skip)]
        span: Span,
        /// Signature name.
        name: String,
        /// Required public members.
        members: Vec<TypedMember>,
    },
    /// `module Name = Functor(Argument, ...)`.
    #[serde(rename = "module_application")]
    ModuleApplyDecl {
        /// Application declaration range.
        #[serde(skip)]
        span: Span,
        /// Name of the instantiated module.
        name: String,
        /// Previously declared functor.
        functor: String,
        /// Previously declared module arguments in parameter order.
        arguments: Vec<String>,
    },
    /// `cue 'name' = trigger`.
    #[serde(rename = "cue")]
    CueDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Cue name (quotes stripped).
        name: String,
        /// Trigger expression.
        trigger: Expr,
    },
    /// `on cue 'name' : body`.
    #[serde(rename = "on_cue")]
    OnCueDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Cue name being responded to.
        name: String,
        /// Body expression that runs when the cue fires.
        body: Expr,
    },
    /// `solver name = strategy(var: ..., val: ..., explore: ..., seed: ...)`.
    #[serde(rename = "solver")]
    SolverDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Plan binding name.
        name: String,
        /// Serializable search strategy.
        plan: neume_solve::SearchPlan,
    },
    /// `constraint name(params) = body`.
    #[serde(rename = "constraint")]
    ConstraintDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Constraint name.
        name: String,
        /// Parameter names in source order.
        #[serde(default)]
        params: Vec<String>,
        /// Constraint body expression.
        body: Expr,
    },
    /// `zoom <selector> : body end`.
    #[serde(rename = "zoom")]
    ZoomBlock {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Zoom selector.
        selector: ZoomSelector,
        /// Body statements.
        body: Vec<Stmt>,
    },
    /// `@on_load body end` (and the on_save / on_export / on_compile siblings).
    #[serde(rename = "hook")]
    HookDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Hook event tag including the leading `@`.
        event: String,
        /// Body statements.
        body: Vec<Stmt>,
    },
    /// `album name = expr`.
    #[serde(rename = "album")]
    AlbumDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Album name.
        name: String,
        /// Album body expression.
        value: Expr,
    },
    /// `macro name [range] [(params)] = body | controls ...`.
    #[serde(rename = "macro")]
    MacroDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Macro name.
        name: String,
        /// Optional `lo..hi` numeric range.
        #[serde(default)]
        range: Option<MacroRange>,
        /// Parameter list (empty when no parens).
        #[serde(default)]
        params: Vec<MacroParam>,
        /// Macro body: a single expression, or a list of controls.
        body: MacroBody,
    },
    /// A typed function and, for a stateful macro, its finite state domain.
    #[serde(rename = "performance_macro")]
    PerformanceMacroDecl {
        /// Source range of this declaration.
        #[serde(skip)]
        span: Span,
        /// Reusable macro name.
        name: String,
        /// Checked function that maps a gesture and CC into named outputs.
        step: String,
        /// Allowed state values, with the initial state first.
        states: Option<Expr>,
    },
    /// Connect physical knobs and musical destinations to one macro instance.
    #[serde(rename = "performance_route")]
    PerformanceRouteDecl {
        /// Source range of this declaration.
        #[serde(skip)]
        span: Span,
        /// Named MIDI input.
        source: String,
        /// Reusable macro name.
        name: String,
        /// Knobs connected to this instance.
        controls: Vec<PerformanceControl>,
        /// Destinations connected to this instance.
        outputs: Vec<PerformanceOutput>,
    },
    /// `mod name = <mod-source>`.
    #[serde(rename = "mod")]
    ModDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Modulation name.
        name: String,
        /// Source kind.
        source: ModSource,
    },
    /// `send name : <effect-chain>`.
    #[serde(rename = "send")]
    SendDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Send name.
        name: String,
        /// Effect chain.
        chain: EffectChain,
    },
    /// `fx <track> : <effect-chain>`. Installs a pre-fader insert
    /// effect on the named track's own signal path. Multiple `fx`
    /// declarations on one track append in source order.
    #[serde(rename = "fx")]
    FxDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Target track (voice) name.
        track: String,
        /// Effect chain.
        chain: EffectChain,
    },
    /// `scene 'name' = <actions>`.
    #[serde(rename = "scene")]
    SceneDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Scene name (quotes stripped).
        name: String,
        /// Scene actions in source order.
        body: Vec<SceneAction>,
    },
    /// `device name = profile { attrs }`.
    #[serde(rename = "device")]
    DeviceDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Local device name.
        name: String,
        /// Profile path (qualified ident parts).
        profile: Vec<String>,
        /// Attribute entries.
        #[serde(default)]
        attrs: Vec<AttrEntry>,
    },
    /// `surface name <clauses>`.
    #[serde(rename = "surface")]
    SurfaceDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Surface name.
        name: String,
        /// Surface clauses in source order.
        body: Vec<SurfaceClause>,
    },
    /// `mapping surface = | := <rules> end`.
    #[serde(rename = "mapping")]
    MappingDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Surface identifier.
        surface: String,
        /// `:=` if the mapping is bind, `=` if it is declare.
        is_bind: bool,
        /// Mapping rules in source order.
        rules: Vec<MappingRule>,
    },
    /// `param <host>.<param-name> = <expr>`. Binds a DSL expression
    /// to a plugin parameter on a given bus or send slot. The `host`
    /// is the local name of a bus or send declaration; `param` is the
    /// plugin parameter identifier (or quoted string when the
    /// parameter carries punctuation a bare identifier cannot).
    #[serde(rename = "param")]
    ParamMapping {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Bus or send name carrying the plugin instance.
        host: String,
        /// Plugin parameter name.
        param: String,
        /// Expression bound to the parameter; evaluated by the
        /// runtime each tick to produce the current control value.
        expr: Expr,
    },
    /// `tempo at bar N = BPM` or `tempo at bar N ramp to BPM over M bars [curve C]`.
    /// Also the surface for `@tempo from X to Y over N bars [curve C]`,
    /// which lifts to `TempoEvent { at_bar: 0.0, kind: Ramp { ... } }`.
    #[serde(rename = "tempo_event")]
    TempoEvent {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Bar position where the event takes effect. Fractional bars
        /// are allowed (`tempo at bar 4.5 = 100`).
        at_bar: f64,
        /// What happens at this bar: a single point or a ramp.
        kind: TempoKind,
    },
    /// `record Name where ...field-list... DEDENT`. Declares a
    /// product-type sort: ADTs / records in the denotational table.
    #[serde(rename = "record")]
    RecordDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Record name.
        name: String,
        /// Field declarations in source order.
        fields: Vec<RecordField>,
    },
    /// `group NAME [submix] { m1 m2 m3 } [volume DB] [pan P] [mute] [solo]`.
    /// Declares a VCA (default) or submix bus aggregating any number
    /// of track or other-group members. With `submix == false` the
    /// group is a pure gain multiplier (VCA). With `submix == true`
    /// the group additionally exposes a routable bus that sums every
    /// member's post-fader signal; that bus can drive a
    /// [`Stmt::SendRoute`] into a `send` return.
    #[serde(rename = "group")]
    GroupDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Group identifier.
        name: String,
        /// `true` if the group exposes a routable summed bus.
        #[serde(default)]
        submix: bool,
        /// Member identifiers (tracks or other groups), in source order.
        members: Vec<String>,
        /// Optional fader override in dB.
        #[serde(default)]
        volume_db: Option<f32>,
        /// Optional pan override in `[-1, 1]`.
        #[serde(default)]
        pan: Option<f32>,
        /// `true` if the group declaration carried a trailing `mute`
        /// keyword. Muting the group mutes every member transitively.
        #[serde(default)]
        mute: bool,
        /// `true` if the group declaration carried a trailing `solo`
        /// keyword. Soloing the group solos every member transitively.
        #[serde(default)]
        solo: bool,
    },
    /// `send <source> -> <return> [amount=DB] [mode=pre|post]`. Routes
    /// a copy of `source` (a track or submix-group name) to a
    /// previously-declared return bus. Distinct from [`Stmt::SendDecl`]
    /// which declares the return bus itself.
    #[serde(rename = "send_route")]
    SendRoute {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Source name: a track / voice name, or a submix group name.
        source: String,
        /// Destination return-bus name (must match a `SendDecl` name).
        return_name: String,
        /// Send level in dB. Defaults to `0.0` when absent.
        #[serde(default)]
        amount_db: f32,
        /// Tap point: `Pre` taps before the source's fader/pan/mute,
        /// `Post` (the default) taps after.
        #[serde(default)]
        mode: SendRouteMode,
    },
    /// `input <name> : midi '<port>' [channel <n>]`. Declares an
    /// external MIDI input source the live runtime opens at session
    /// start; routes (see [`Stmt::RouteDecl`]) consume events from
    /// it. `channel` is a MIDI channel (1-16, source-level); when
    /// present, only channel-voice messages on that channel are
    /// admitted into the source.
    #[serde(rename = "input")]
    InputDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Local input name (used by `route <name> ...`).
        name: String,
        /// MIDI port substring; the runtime opens every port whose
        /// name contains this substring.
        port: String,
        /// Optional source-level channel filter (`1..=16`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
    },
    /// `route <source> [filter] -> <target>`. Maps inbound events
    /// from an [`Stmt::InputDecl`]'s source to a runtime destination.
    /// The source may name either an `input` (ad-hoc MIDI port) or a
    /// `device` (a port + channel pair resolved against the device's
    /// profile attributes).
    #[serde(rename = "route")]
    RouteDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Source name (matches an `InputDecl::name` or a `DeviceDecl::name`).
        source: String,
        /// Filter on which events from the source the route consumes.
        filter: RouteFilter,
        /// Where the matched events go.
        target: RouteTarget,
        /// Optional checked function mapping a seven-bit CC value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mapping: Option<String>,
    },
    /// `@midi-clock master on '<port>'`, `@midi-clock slave on '<port>'`,
    /// or one of the setting forms (`send-transport on/off`,
    /// `pll-bandwidth <n>`, `offset-ms <n>`). Setting forms attach to
    /// the most-recently declared role in source order; the live
    /// runtime collapses every `MidiClockDecl` into a single
    /// `MidiClockConfig`.
    #[serde(rename = "midi_clock")]
    MidiClockDecl {
        /// Source range of this statement.
        #[serde(skip)]
        span: Span,
        /// Which form of `@midi-clock` this is.
        body: MidiClockBody,
    },
}

impl Stmt {
    /// Source range of this statement.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::Directive { span, .. }
            | Self::ClickDecl { span, .. }
            | Self::CountInDecl { span, .. }
            | Self::TheoryDecl { span, .. }
            | Self::BusDecl { span, .. }
            | Self::InstrumentDecl { span, .. }
            | Self::VoiceDecl { span, .. }
            | Self::InlineVoiceDecl { span, .. }
            | Self::RoleVoicesDecl { span, .. }
            | Self::LoopDecl { span, .. }
            | Self::SectionDecl { span, .. }
            | Self::ImprovDecl { span, .. }
            | Self::TransformDecl { span, .. }
            | Self::LetDecl { span, .. }
            | Self::TypeSignatureDecl { span, .. }
            | Self::EffectDecl { span, .. }
            | Self::EffectLawDecl { span, .. }
            | Self::HandlerLawCheck { span, .. }
            | Self::LensLawCheck { span, .. }
            | Self::ValueDecl { span, .. }
            | Self::ImportDecl { span, .. }
            | Self::ExportDecl { span, .. }
            | Self::ModuleDecl { span, .. }
            | Self::ModuleSignatureDecl { span, .. }
            | Self::ModuleApplyDecl { span, .. }
            | Self::CueDecl { span, .. }
            | Self::OnCueDecl { span, .. }
            | Self::SolverDecl { span, .. }
            | Self::ConstraintDecl { span, .. }
            | Self::ZoomBlock { span, .. }
            | Self::HookDecl { span, .. }
            | Self::AlbumDecl { span, .. }
            | Self::MacroDecl { span, .. }
            | Self::PerformanceMacroDecl { span, .. }
            | Self::PerformanceRouteDecl { span, .. }
            | Self::ModDecl { span, .. }
            | Self::SendDecl { span, .. }
            | Self::FxDecl { span, .. }
            | Self::SceneDecl { span, .. }
            | Self::DeviceDecl { span, .. }
            | Self::SurfaceDecl { span, .. }
            | Self::MappingDecl { span, .. }
            | Self::ParamMapping { span, .. }
            | Self::TempoEvent { span, .. }
            | Self::RecordDecl { span, .. }
            | Self::GroupDecl { span, .. }
            | Self::SendRoute { span, .. }
            | Self::InputDecl { span, .. }
            | Self::RouteDecl { span, .. }
            | Self::MidiClockDecl { span, .. } => *span,
            Self::UseDecl(package_use) => package_use.span,
        }
    }
}

/// Pre- or post-fader tap point for a [`Stmt::SendRoute`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SendRouteMode {
    /// Tap before the source's fader, pan, and mute.
    Pre,
    /// Tap after the source's fader, pan, and mute (default).
    #[default]
    Post,
}

/// Shape of a tempo transition or hold segment. `Hold` denotes a
/// step function: the tempo jumps to the new value and stays there
/// until the next point. The named curves match the cubic-bezier
/// ease shapes used by Live and Logic.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TempoCurve {
    /// Step function: jump to the target tempo.
    Hold,
    /// Constant-slope BPM interpolation.
    Linear,
    /// Slow start, fast finish (cubic-bezier `(0.42, 0.0, 1.0, 1.0)`).
    EaseIn,
    /// Fast start, slow finish (cubic-bezier `(0.0, 0.0, 0.58, 1.0)`).
    EaseOut,
    /// S-curve (cubic-bezier `(0.42, 0.0, 0.58, 1.0)`).
    EaseInOut,
}

impl TempoCurve {
    /// Parse a curve identifier (e.g. `linear`, `ease-in`, `ease-out`,
    /// `ease-in-out`, `hold`, with or without dashes). Returns `None`
    /// when the spelling is unrecognised.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "linear" => Some(Self::Linear),
            "ease-in" | "easein" => Some(Self::EaseIn),
            "ease-out" | "easeout" => Some(Self::EaseOut),
            "ease-in-out" | "easeinout" => Some(Self::EaseInOut),
            "hold" | "step" => Some(Self::Hold),
            _ => None,
        }
    }

    /// Canonical spelling used by the unparser.
    #[must_use]
    pub fn as_token(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Linear => "linear",
            Self::EaseIn => "ease-in",
            Self::EaseOut => "ease-out",
            Self::EaseInOut => "ease-in-out",
        }
    }
}

/// The kind of tempo event introduced by a `tempo at bar N = ...` or
/// `tempo at bar N ramp to ... over ... curve ...` statement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tempo_kind")]
pub enum TempoKind {
    /// `tempo at bar N = BPM`: a single tempo point.
    #[serde(rename = "set")]
    Set {
        /// Instantaneous BPM at the point.
        bpm: f64,
    },
    /// `tempo at bar N ramp to BPM over N bars [curve C]`:
    /// a ramp from the previous tempo (or `from_bpm` when set) to
    /// `target_bpm` lasting `over_bars` bars under `curve`.
    #[serde(rename = "ramp")]
    Ramp {
        /// Explicit starting BPM. `Some` only when the source form
        /// was `@tempo from X to Y over N bars`; the runtime seeds a
        /// `Set { X }` at the event's tick before applying the ramp.
        /// `None` means "continue from whatever BPM the prior point
        /// established".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_bpm: Option<f64>,
        /// Target BPM at the segment end.
        target_bpm: f64,
        /// Duration of the ramp in bars.
        over_bars: f64,
        /// Shape of the ramp.
        curve: TempoCurve,
    },
}

/// Filter on which events from a MIDI input source a route consumes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "filter")]
pub enum RouteFilter {
    /// No filter: every channel-voice message goes through.
    #[serde(rename = "any")]
    Any,
    /// Note-on / note-off only. `range` optionally narrows to a key
    /// range; `channel` optionally narrows to a single channel (1-16,
    /// source-level).
    #[serde(rename = "note")]
    Note {
        /// `Some((lo, hi))` to restrict to MIDI keys in `[lo, hi]`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(u8, u8)>,
        /// Optional source-level channel filter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
    },
    /// CC change with a fixed controller number.
    #[serde(rename = "cc")]
    Cc {
        /// CC number `0..=127`.
        number: u8,
        /// Optional source-level channel filter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
    },
}

/// Connect a controller gesture to one typed macro input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceControl {
    /// CC and optional channel, or `Any` for a CV source.
    pub filter: RouteFilter,
    /// Nullary variant label passed to the step function.
    pub gesture: String,
    /// Sample a physical audio input instead of a MIDI controller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cv: Option<PerformanceCv>,
    /// Take the latest value on the downbeat. CV always uses the downbeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downbeat: Option<bool>,
}

/// Two-point calibration of a physical input to a macro's control range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceCv {
    /// One-based channel of the negotiated audio input stream.
    pub channel: u16,
    /// Normalized sample that maps to macro value 0.
    pub low: f64,
    /// Normalized sample that maps to macro value 127.
    pub high: f64,
}

impl PerformanceCv {
    /// Whether both distinct calibration points are on the input scale.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.channel != 0
            && (-1.0..=1.0).contains(&self.low)
            && (-1.0..=1.0).contains(&self.high)
            && (self.high - self.low).abs() >= 1e-6
    }

    /// Convert a captured sample to the macro's finite input range.
    #[must_use]
    pub fn measure(self, sample: f32) -> Option<u8> {
        if !self.is_valid() || !sample.is_finite() {
            return None;
        }
        let fraction = ((f64::from(sample) - self.low) / (self.high - self.low)).clamp(0.0, 1.0);
        Some((127.0 * fraction).round() as u8)
    }
}

impl PerformanceControl {
    /// Whether the control waits for the transport's next bar.
    #[must_use]
    pub fn on_downbeat(&self) -> bool {
        self.cv.is_some() || self.downbeat == Some(true)
    }
}

/// Connect one typed macro output lane to a musical destination.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceOutput {
    /// Label in the macro's result record.
    pub lane: String,
    /// Scene bank or parameter.
    pub target: RouteTarget,
}

/// Destination of a [`Stmt::RouteDecl`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target")]
pub enum RouteTarget {
    /// `<bus_name>` - send the event to a declared bus's track.
    #[serde(rename = "bus")]
    Bus {
        /// Bus or voice name; the runtime resolves it to the track
        /// output that carries the bus's plugin / synth.
        name: String,
    },
    /// `<host>.<param>` - drive a plugin parameter mapping target.
    #[serde(rename = "param")]
    Param {
        /// Bus / send name carrying the plugin instance.
        host: String,
        /// Plugin parameter name.
        name: String,
    },
    /// `command '<name>'` - fire a runtime control command (`play`,
    /// `stop`, `rewind`, ...).
    #[serde(rename = "command")]
    Command {
        /// Command name; one of `play`, `stop`, `rewind`.
        name: String,
    },
    /// `scene <idx>` - launch a scene column by index.
    #[serde(rename = "scene")]
    Scene {
        /// Scene index (0-based).
        index: usize,
    },
    /// `scene ['name', ...]` - select a scene through a checked CC mapping.
    #[serde(rename = "scene_bank")]
    SceneBank {
        /// Scene names in mapping output order.
        scenes: Vec<String>,
    },
    /// `launch track '<name>' scene <idx>` - launch a single clip cell.
    #[serde(rename = "launch_clip")]
    LaunchClip {
        /// Track name.
        track: String,
        /// Scene index.
        scene: usize,
    },
}

/// Master / slave role for `@midi-clock`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MidiClockRole {
    /// `master`: neume generates 24 PPQ clock + transport messages on
    /// the named port.
    Master,
    /// `slave`: neume listens to 24 PPQ clock + transport messages on
    /// the named port and slaves its transport to them via a PLL.
    Slave,
}

/// Body of one `@midi-clock` declaration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form")]
pub enum MidiClockBody {
    /// `master on 'port'` / `slave on 'port'`.
    #[serde(rename = "role")]
    Role {
        /// Master or slave.
        role: MidiClockRole,
        /// Port substring (quoted in the source).
        port: String,
    },
    /// `send-transport on|off`. Default is `on`.
    #[serde(rename = "send_transport")]
    SendTransport {
        /// `true` for `on`, `false` for `off`.
        enabled: bool,
    },
    /// `pll-bandwidth <number>`. Range `0.01..=1.0`; clamped at use.
    #[serde(rename = "pll_bandwidth")]
    PllBandwidth {
        /// Bandwidth value.
        value: f64,
    },
    /// `offset-ms <number>`. Latency compensation in milliseconds.
    #[serde(rename = "offset_ms")]
    OffsetMs {
        /// Offset in milliseconds.
        value: f64,
    },
}

/// One field on a record declaration: `name : sort`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordField {
    /// Field name.
    pub name: String,
    /// Field sort.
    pub sort: SortExpr,
}

/// A sort (type) expression. Bare identifiers, qualified paths, and
/// parametric indexing (`Pattern[T]`) cover the supported surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "sort")]
pub enum SortExpr {
    /// `Identifier`.
    #[serde(rename = "ident")]
    Identifier {
        /// Sort name.
        name: String,
    },
    /// `a.b.c` qualified sort.
    #[serde(rename = "qualified")]
    Qualified {
        /// Path segments.
        parts: Vec<String>,
    },
    /// `Base[T1, T2, ...]` indexed sort (parametric types, GADT-style
    /// indexed families, higher-kinded shapes).
    #[serde(rename = "index")]
    Index {
        /// Base sort name (path joined with `.`).
        base: Vec<String>,
        /// Index parameters.
        params: Vec<SortExpr>,
    },
}

/// Numeric range carried by a macro decl.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroRange {
    /// Lower bound.
    pub lo: f64,
    /// Upper bound.
    pub hi: f64,
}

/// One macro parameter `name [: sort] [= default]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroParam {
    /// Parameter name.
    pub name: String,
    /// Optional sort identifier.
    #[serde(default)]
    pub sort: Option<String>,
    /// Optional default expression.
    #[serde(default)]
    pub default: Option<Expr>,
}

/// One macro control row `target lo..hi [unit]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroControl {
    /// Target qualified-ident path.
    pub target: Vec<String>,
    /// Lower bound expression.
    pub range_low: Expr,
    /// Upper bound expression.
    pub range_high: Expr,
    /// Optional unit identifier.
    #[serde(default)]
    pub unit: Option<String>,
}

/// `MacroDecl` body: an expression, or a list of control rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "macro_body")]
pub enum MacroBody {
    /// `= expr`.
    #[serde(rename = "expr")]
    Expr {
        /// Macro body expression.
        body: Expr,
    },
    /// `controls c1 c2 ...`.
    #[serde(rename = "controls")]
    Controls {
        /// Control rows in source order.
        rows: Vec<MacroControl>,
    },
}

/// One `mod ... = <source>` source kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mod_source")]
pub enum ModSource {
    /// `lfo k1=v1 k2=v2 ...`.
    #[serde(rename = "lfo")]
    Lfo {
        /// Keyword arguments.
        kwargs: Vec<KwArg>,
    },
    /// `env k1=v1 ... [trigger expr]`.
    #[serde(rename = "env")]
    Env {
        /// Keyword arguments.
        kwargs: Vec<KwArg>,
        /// Optional `trigger` expression.
        #[serde(default)]
        trigger: Option<Expr>,
    },
    /// `env.follow source [k=v ...]`.
    #[serde(rename = "follow")]
    Follow {
        /// Source expression to follow.
        source: Expr,
        /// Keyword arguments.
        #[serde(default)]
        kwargs: Vec<KwArg>,
    },
    /// `cc N`.
    #[serde(rename = "cc")]
    Cc {
        /// CC number.
        number: i64,
    },
    /// Bare expression.
    #[serde(rename = "expr")]
    Expr {
        /// Source expression.
        body: Expr,
    },
}

/// Effect chain carried by a `send` declaration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectChain {
    /// Effect kind identifier.
    pub kind: String,
    /// Keyword arguments.
    #[serde(default)]
    pub kwargs: Vec<KwArg>,
}

/// One scene action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "scene_action")]
pub enum SceneAction {
    /// `mute [v1, v2, ...]`.
    #[serde(rename = "mute")]
    Mute {
        /// Voices to mute.
        voices: Vec<String>,
    },
    /// `unmute all` or `unmute [v1, v2, ...]`.
    #[serde(rename = "unmute")]
    Unmute {
        /// Voices to unmute, or `None` for `all`.
        #[serde(default)]
        voices: Option<Vec<String>>,
    },
    /// `target.path = value`.
    #[serde(rename = "set")]
    Set {
        /// Target qualified path.
        target: Vec<String>,
        /// Value expression.
        value: Expr,
    },
}

/// One surface-decl clause.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "surface_clause")]
pub enum SurfaceClause {
    /// `layout expr`.
    #[serde(rename = "layout")]
    Layout {
        /// Layout expression.
        body: Expr,
    },
    /// `control_protocol 'name'`.
    #[serde(rename = "control_protocol")]
    ControlProtocol {
        /// Protocol name (quotes stripped).
        protocol: String,
    },
    /// `caps expr`.
    #[serde(rename = "caps")]
    Caps {
        /// Capability expression.
        body: Expr,
    },
}

/// One `mapping ...` rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mapping_rule")]
pub enum MappingRule {
    /// `<sensor> -> target [(modifiers)]`.
    #[serde(rename = "binding")]
    Binding {
        /// Sensor pattern.
        sensor: SensorPat,
        /// Target expression.
        target: Expr,
        /// Optional binding modifiers.
        #[serde(default)]
        modifiers: Vec<BindingModifier>,
    },
    /// `on press|release|hold <sensor> [N ms]: <body>`.
    #[serde(rename = "event")]
    Event {
        /// Event kind.
        event: EventKind,
        /// Sensor pattern.
        sensor: SensorPat,
        /// Optional duration expression.
        #[serde(default)]
        duration_ms: Option<Expr>,
        /// Action expression fired when the event triggers.
        action: Box<Expr>,
    },
}

/// Event-rule kind.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// `press`.
    Press,
    /// `release`.
    Release,
    /// `hold`.
    Hold,
}

/// One sensor pattern `kind [index]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SensorPat {
    /// Sensor kind identifier (`pad`, `knob`, `fader`, `grid`, ...).
    pub kind: String,
    /// Optional sensor index.
    #[serde(default)]
    pub index: Option<SensorIndex>,
}

/// Sensor index shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "sensor_index")]
pub enum SensorIndex {
    /// Single integer index.
    #[serde(rename = "integer")]
    Integer {
        /// The integer value.
        value: i64,
    },
    /// `(row, col)` pair.
    #[serde(rename = "pair")]
    Pair {
        /// Row index.
        row: i64,
        /// Column index.
        col: i64,
    },
    /// `[a, b, c]` explicit list.
    #[serde(rename = "list")]
    List {
        /// Integer values in order.
        values: Vec<i64>,
    },
    /// `start..end` range.
    #[serde(rename = "range")]
    Range {
        /// Range value.
        range: BarRange,
    },
    /// `(rows, cols)` 2-D range.
    #[serde(rename = "range_pair")]
    RangePair {
        /// Row range.
        rows: BarRange,
        /// Column range.
        cols: BarRange,
    },
    /// `:tag` symbol.
    #[serde(rename = "symbol")]
    Symbol {
        /// Symbol body.
        name: String,
    },
}

/// One binding modifier `key [= value]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BindingModifier {
    /// Modifier key.
    pub key: String,
    /// Optional value expression.
    #[serde(default)]
    pub value: Option<Expr>,
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    //! Serde JSON round-trip tests for every major AST union. Each test
    //! constructs a representative value, serialises with
    //! `serde_json::to_string`, deserialises back, and checks structural
    //! equality. This locks the tag strings and field names in place
    //! across releases.
    use super::*;
    use neume_bus::PortKind;

    fn round_trip<T>(v: &T)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let json = serde_json::to_string(v).expect("serialise");
        let back: T = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(v, &back, "serde round-trip mismatch: {json}");
    }

    fn ident(name: &str) -> Expr {
        Expr::Identifier {
            span: Span::default(),
            name: name.into(),
        }
    }

    #[test]
    fn source_spans_do_not_change_serde_bytes() {
        let with_spans = Program {
            statements: vec![Stmt::LetDecl {
                name: "motif".into(),
                value: Expr::Identifier {
                    name: "seed".into(),
                    span: Span::new(12, 16),
                },
                span: Span::new(3, 16),
            }],
        };
        let without_spans = Program {
            statements: vec![Stmt::LetDecl {
                name: "motif".into(),
                value: ident("seed"),
                span: Span::default(),
            }],
        };

        let populated_json = serde_json::to_vec(&with_spans).expect("serialize populated AST");
        let default_json = serde_json::to_vec(&without_spans).expect("serialize default AST");
        assert_eq!(populated_json, default_json);
        assert!(
            !String::from_utf8(populated_json.clone())
                .expect("JSON is UTF-8")
                .contains("\"span\"")
        );

        let decoded: Program =
            serde_json::from_slice(&populated_json).expect("deserialize span-free AST");
        assert!(decoded.statements[0].span().is_empty());
        let Stmt::LetDecl { value, .. } = &decoded.statements[0] else {
            panic!("expected let declaration");
        };
        assert!(value.span().expect("identifier span").is_empty());
    }

    // ===== Expr variants =====

    #[test]
    fn expr_pitch_round_trips() {
        round_trip(&Expr::PitchAtom {
            midi: 60,
            original: "C4".into(),
        });
    }

    #[test]
    fn expr_number_round_trips() {
        round_trip(&Expr::Number {
            value: 1.5,
            is_float: true,
            unit: "ms".into(),
        });
    }

    #[test]
    fn expr_fraction_round_trips() {
        round_trip(&Expr::Fraction {
            numerator: 3,
            denominator: 4,
        });
    }

    #[test]
    fn expr_symbol_round_trips() {
        round_trip(&Expr::Symbol { name: "tag".into() });
    }

    #[test]
    fn expr_mini_round_trips() {
        round_trip(&Expr::MiniString {
            source: "bd ~".into(),
        });
    }

    #[test]
    fn expr_string_round_trips() {
        round_trip(&Expr::StringLit { value: "hi".into() });
    }

    #[test]
    fn expr_identifier_round_trips() {
        round_trip(&ident("foo"));
    }

    #[test]
    fn expr_pipe_round_trips() {
        round_trip(&Expr::Pipe {
            span: Span::default(),
            left: Box::new(ident("a")),
            right: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_compose_round_trips() {
        round_trip(&Expr::Compose {
            left: Box::new(ident("a")),
            right: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_stack_round_trips() {
        round_trip(&Expr::Stack {
            left: Box::new(ident("a")),
            right: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_binop_round_trips() {
        round_trip(&Expr::BinOp {
            op: "+".into(),
            left: Box::new(ident("a")),
            right: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_unary_round_trips() {
        round_trip(&Expr::Unary {
            op: "-".into(),
            operand: Box::new(ident("a")),
        });
    }

    #[test]
    fn expr_call_round_trips() {
        round_trip(&Expr::Call {
            span: Span::default(),
            func: "f".into(),
            args: vec![ident("x")],
            kwargs: vec![KwArg {
                key: "k".into(),
                value: ident("v"),
            }],
        });
    }

    #[test]
    fn expr_field_round_trips() {
        round_trip(&Expr::FieldAccess {
            obj: Box::new(ident("o")),
            field_name: "f".into(),
        });
    }

    #[test]
    fn expr_index_round_trips() {
        round_trip(&Expr::Index {
            obj: Box::new(ident("o")),
            index: Box::new(ident("i")),
        });
    }

    #[test]
    fn expr_list_round_trips() {
        round_trip(&Expr::ListExpr {
            items: vec![ident("a"), ident("b")],
        });
    }

    #[test]
    fn expr_tuple_round_trips() {
        round_trip(&Expr::TupleExpr {
            items: vec![ident("a"), ident("b")],
        });
    }

    #[test]
    fn expr_qualified_round_trips() {
        round_trip(&Expr::QualifiedIdent {
            span: Span::default(),
            parts: vec!["a".into(), "b".into()],
        });
    }

    #[test]
    fn expr_if_round_trips() {
        round_trip(&Expr::If {
            cond: Box::new(ident("c")),
            then: Box::new(ident("t")),
            otherwise: Box::new(ident("e")),
        });
    }

    #[test]
    fn expr_let_round_trips() {
        round_trip(&Expr::Let {
            name: "x".into(),
            value: Box::new(ident("v")),
            body: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_match_round_trips() {
        round_trip(&Expr::Match {
            scrutinee: Box::new(ident("s")),
            cases: vec![MatchCase {
                pat: MatchPattern::Wildcard,
                guard: None,
                body: ident("b"),
            }],
        });
    }

    #[test]
    fn expr_do_round_trips() {
        round_trip(&Expr::Do {
            body: vec![
                DoStmt::Let {
                    name: "x".into(),
                    value: ident("v"),
                },
                DoStmt::Yield { value: ident("v") },
                DoStmt::Expr { value: ident("e") },
            ],
        });
    }

    #[test]
    fn expr_quote_round_trips() {
        round_trip(&Expr::Quote {
            path: vec!["a".into(), "b".into()],
            transform: Box::new(ident("l")),
        });
    }

    #[test]
    fn expr_at_round_trips() {
        round_trip(&Expr::At {
            inner: Box::new(ident("x")),
            range: ZoomSelector::Section { name: "A".into() },
        });
    }

    #[test]
    fn expr_perform_round_trips() {
        round_trip(&Expr::Perform {
            op: "op".into(),
            args: vec![ident("a")],
        });
    }

    #[test]
    fn expr_branch_round_trips() {
        round_trip(&Expr::Branch {
            tag: "t".into(),
            body: Box::new(ident("b")),
        });
    }

    #[test]
    fn expr_commit_round_trips() {
        round_trip(&Expr::Commit { tag: "t".into() });
    }

    #[test]
    fn expr_arc_round_trips() {
        round_trip(&Expr::Arc {
            items: vec![ident("p")],
            curve: "sunset".into(),
        });
    }

    #[test]
    fn expr_automate_round_trips() {
        round_trip(&Expr::Automate {
            curve: "exp".into(),
            from: Box::new(ident("a")),
            to: Box::new(ident("b")),
            span: Box::new(ident("s")),
            unit: "bars".into(),
        });
    }

    #[test]
    fn expr_loop_forever_round_trips() {
        round_trip(&Expr::LoopForever {
            body: Box::new(ident("x")),
        });
    }

    #[test]
    fn expr_cycle_round_trips() {
        round_trip(&Expr::Cycle {
            body: Box::new(ident("x")),
        });
    }

    #[test]
    fn expr_weighted_choice_round_trips() {
        round_trip(&Expr::WeightedChoice {
            span: Span::default(),
            label: None,
            items: vec![ident("a"), ident("b")],
        });
    }

    #[test]
    fn expr_seed_round_trips() {
        round_trip(&Expr::Seed {
            label: "take2".into(),
            body: Box::new(ident("phrase")),
        });
    }

    #[test]
    fn expr_record_round_trips() {
        round_trip(&Expr::RecordExpr {
            span: Span::default(),
            name: vec!["Point".into()],
            fields: vec![KwArg {
                key: "x".into(),
                value: ident("1"),
            }],
        });
    }

    // ===== TransformBody =====

    #[test]
    fn transform_body_short_round_trips() {
        round_trip(&TransformBody::Short { expr: ident("e") });
    }

    #[test]
    fn transform_body_long_round_trips() {
        round_trip(&TransformBody::Long {
            source: "S".into(),
            target: "T".into(),
            rules: vec![TransformRule {
                lhs: ident("a"),
                rhs: ident("b"),
            }],
            complement: vec!["c".into()],
        });
    }

    // ===== MacroBody =====

    #[test]
    fn macro_body_expr_round_trips() {
        round_trip(&MacroBody::Expr { body: ident("e") });
    }

    #[test]
    fn macro_body_controls_round_trips() {
        round_trip(&MacroBody::Controls {
            rows: vec![MacroControl {
                target: vec!["x".into()],
                range_low: ident("a"),
                range_high: ident("b"),
                unit: Some("ms".into()),
            }],
        });
    }

    // ===== ModSource =====

    #[test]
    fn mod_source_lfo_round_trips() {
        round_trip(&ModSource::Lfo {
            kwargs: vec![KwArg {
                key: "rate".into(),
                value: ident("2"),
            }],
        });
    }

    #[test]
    fn mod_source_env_round_trips() {
        round_trip(&ModSource::Env {
            kwargs: vec![],
            trigger: Some(ident("t")),
        });
    }

    #[test]
    fn mod_source_follow_round_trips() {
        round_trip(&ModSource::Follow {
            source: ident("s"),
            kwargs: vec![],
        });
    }

    #[test]
    fn mod_source_cc_round_trips() {
        round_trip(&ModSource::Cc { number: 1 });
    }

    #[test]
    fn mod_source_expr_round_trips() {
        round_trip(&ModSource::Expr { body: ident("e") });
    }

    // ===== BusBody =====

    #[test]
    fn bus_body_target_round_trips() {
        round_trip(&BusBody::Target(BusTarget {
            kind: PortKind::Midi,
            value: "IAC".into(),
            plugin: None,
            preset: None,
        }));
        round_trip(&BusBody::Target(BusTarget {
            kind: PortKind::Vst3,
            value: "p.vst3".into(),
            plugin: Some("Prophet-5 V".into()),
            preset: Some("/tmp/x.vstpreset".into()),
        }));
    }

    #[test]
    fn bus_body_projection_serializes() {
        // `BusBody::Projection(Expr)` is a tuple variant: serde flattens
        // the inner `Expr`'s `form` tag against `BusBody`'s `form` tag,
        // which makes a free-standing JSON round-trip ambiguous. The
        // serialise direction still produces a stable wire form that
        // downstream readers (panproto bridges) consume.
        let v = BusBody::Projection(ident("x"));
        let json = serde_json::to_string(&v).expect("serialise");
        assert!(json.contains("projection") || json.contains("ident"));
    }

    // ===== MatchPattern =====

    #[test]
    fn match_pattern_round_trips() {
        round_trip(&MatchPattern::Identifier { name: "x".into() });
        round_trip(&MatchPattern::Symbol { name: "t".into() });
        round_trip(&MatchPattern::Integer { value: 1 });
        round_trip(&MatchPattern::StringLit { value: "s".into() });
        round_trip(&MatchPattern::Wildcard);
    }

    // ===== DoStmt =====

    #[test]
    fn do_stmt_round_trips() {
        round_trip(&DoStmt::Let {
            name: "x".into(),
            value: ident("v"),
        });
        round_trip(&DoStmt::Yield { value: ident("v") });
        round_trip(&DoStmt::Expr { value: ident("e") });
    }

    // ===== Stmt =====

    #[test]
    fn stmt_directive_round_trips() {
        round_trip(&Stmt::Directive {
            span: Span::default(),
            name: "@bpm".into(),
            value: ident("128"),
        });
    }

    #[test]
    fn stmt_midi_clock_round_trips() {
        round_trip(&Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::Role {
                role: MidiClockRole::Master,
                port: "IAC".into(),
            },
        });
        round_trip(&Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::Role {
                role: MidiClockRole::Slave,
                port: "Octa".into(),
            },
        });
        round_trip(&Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::SendTransport { enabled: false },
        });
        round_trip(&Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::PllBandwidth { value: 0.25 },
        });
        round_trip(&Stmt::MidiClockDecl {
            span: Span::default(),
            body: MidiClockBody::OffsetMs { value: -1.5 },
        });
    }

    #[test]
    fn stmt_bus_round_trips() {
        round_trip(&Stmt::BusDecl {
            span: Span::default(),
            name: "drums".into(),
            body: BusBody::Target(BusTarget {
                kind: PortKind::Midi,
                value: "IAC".into(),
                plugin: None,
                preset: None,
            }),
            attrs: vec![AttrEntry {
                key: "ch".into(),
                value: AttrValue::Integer(10),
            }],
        });
    }

    #[test]
    fn stmt_voice_round_trips() {
        round_trip(&Stmt::VoiceDecl {
            span: Span::default(),
            name: "kick".into(),
            bus: "drums".into(),
            body: ident("x"),
        });
    }

    #[test]
    fn stmt_section_round_trips() {
        round_trip(&Stmt::SectionDecl {
            span: Span::default(),
            name: "A".into(),
            unit: SectionUnit::Bars,
            range: Some(BarRange { start: 0, end: 16 }),
            voices: SectionVoices::All,
            strategy: String::new(),
            scene: String::new(),
            intensity: None,
            theory_override: None,
            click: None,
        });
    }

    #[test]
    fn stmt_click_round_trips() {
        round_trip(&Stmt::ClickDecl {
            span: Span::default(),
            enabled: true,
            accent_on: 1,
            volume_db: -12.0,
            frequency_hz: 1000.0,
            accent_frequency_hz: 1500.0,
        });
        round_trip(&Stmt::ClickDecl {
            span: Span::default(),
            enabled: false,
            accent_on: 3,
            volume_db: -6.0,
            frequency_hz: 880.0,
            accent_frequency_hz: 1320.0,
        });
    }

    #[test]
    fn stmt_count_in_round_trips() {
        round_trip(&Stmt::CountInDecl {
            span: Span::default(),
            bars: 2,
        });
    }

    #[test]
    fn stmt_section_with_click_round_trips() {
        round_trip(&Stmt::SectionDecl {
            span: Span::default(),
            name: "silent".into(),
            unit: SectionUnit::Bars,
            range: Some(BarRange { start: 8, end: 12 }),
            voices: SectionVoices::All,
            strategy: String::new(),
            scene: String::new(),
            intensity: None,
            theory_override: None,
            click: Some(false),
        });
    }

    #[test]
    fn stmt_module_round_trips() {
        round_trip(&Stmt::ModuleDecl {
            signature: None,
            span: Span::default(),
            name: "M".into(),
            params: vec![ModuleParam {
                name: "x".into(),
                sort: "Pitch".into(),
                default: None,
            }],
            extends: vec!["P".into()],
            exports: vec!["e".into()],
            body: vec![],
        });
    }

    #[test]
    fn stmt_record_round_trips() {
        round_trip(&Stmt::RecordDecl {
            span: Span::default(),
            name: "P".into(),
            fields: vec![RecordField {
                name: "x".into(),
                sort: SortExpr::Identifier {
                    name: "Pitch".into(),
                },
            }],
        });
    }

    // ===== TempoEvent / TempoKind / TempoCurve =====

    #[test]
    fn tempo_curve_round_trips() {
        for c in [
            TempoCurve::Hold,
            TempoCurve::Linear,
            TempoCurve::EaseIn,
            TempoCurve::EaseOut,
            TempoCurve::EaseInOut,
        ] {
            round_trip(&c);
        }
    }

    #[test]
    fn tempo_kind_set_round_trips() {
        round_trip(&TempoKind::Set { bpm: 120.0 });
    }

    #[test]
    fn tempo_kind_ramp_round_trips() {
        round_trip(&TempoKind::Ramp {
            from_bpm: None,
            target_bpm: 140.0,
            over_bars: 8.0,
            curve: TempoCurve::EaseInOut,
        });
        round_trip(&TempoKind::Ramp {
            from_bpm: Some(92.0),
            target_bpm: 140.0,
            over_bars: 16.0,
            curve: TempoCurve::Linear,
        });
    }

    #[test]
    fn stmt_tempo_event_round_trips() {
        round_trip(&Stmt::TempoEvent {
            span: Span::default(),
            at_bar: 0.0,
            kind: TempoKind::Ramp {
                from_bpm: Some(92.0),
                target_bpm: 140.0,
                over_bars: 16.0,
                curve: TempoCurve::Linear,
            },
        });
        round_trip(&Stmt::TempoEvent {
            span: Span::default(),
            at_bar: 8.0,
            kind: TempoKind::Set { bpm: 100.0 },
        });
    }

    // ===== AttrValue (untagged) =====

    #[test]
    fn attr_value_round_trips() {
        // `AttrValue` is `#[serde(untagged)]`, so the integer and float
        // shapes round-trip cleanly, but the two string-shaped variants
        // (`String` and `Bare`) share a wire form and collapse to
        // `String` on the way back. We exercise the shapes we can pin
        // down and serialise-only-check the bare variant.
        round_trip(&AttrValue::Integer(10));
        round_trip(&AttrValue::Float(0.5));
        round_trip(&AttrValue::String("s".into()));
        let bare = AttrValue::Bare("b".into());
        let json = serde_json::to_string(&bare).unwrap();
        assert_eq!(json, "\"b\"");
    }

    // ===== SortExpr =====

    #[test]
    fn sort_expr_round_trips() {
        round_trip(&SortExpr::Identifier {
            name: "Pitch".into(),
        });
        round_trip(&SortExpr::Qualified {
            parts: vec!["a".into(), "b".into()],
        });
        round_trip(&SortExpr::Index {
            base: vec!["Pattern".into()],
            params: vec![SortExpr::Identifier { name: "T".into() }],
        });
    }

    // ===== SensorIndex =====

    #[test]
    fn sensor_index_round_trips() {
        round_trip(&SensorIndex::Integer { value: 1 });
        round_trip(&SensorIndex::Pair { row: 1, col: 2 });
        round_trip(&SensorIndex::List {
            values: vec![1, 2, 3],
        });
        round_trip(&SensorIndex::Range {
            range: BarRange { start: 0, end: 4 },
        });
        round_trip(&SensorIndex::Symbol { name: "t".into() });
    }

    // ===== MappingRule =====

    #[test]
    fn mapping_rule_round_trips() {
        round_trip(&MappingRule::Binding {
            sensor: SensorPat {
                kind: "pad".into(),
                index: Some(SensorIndex::Integer { value: 1 }),
            },
            target: ident("kick"),
            modifiers: vec![],
        });
        round_trip(&MappingRule::Event {
            event: EventKind::Press,
            sensor: SensorPat {
                kind: "pad".into(),
                index: None,
            },
            duration_ms: None,
            action: Box::new(ident("a")),
        });
    }

    // ===== SceneAction =====

    #[test]
    fn scene_action_round_trips() {
        round_trip(&SceneAction::Mute {
            voices: vec!["k".into()],
        });
        round_trip(&SceneAction::Unmute { voices: None });
        round_trip(&SceneAction::Set {
            target: vec!["x".into()],
            value: ident("v"),
        });
    }

    // ===== SurfaceClause =====

    #[test]
    fn surface_clause_round_trips() {
        round_trip(&SurfaceClause::Layout { body: ident("g") });
        round_trip(&SurfaceClause::ControlProtocol {
            protocol: "lp".into(),
        });
        round_trip(&SurfaceClause::Caps { body: ident("rgb") });
    }

    // ===== ZoomSelector =====

    #[test]
    fn zoom_selector_round_trips() {
        round_trip(&ZoomSelector::Section { name: "A".into() });
        round_trip(&ZoomSelector::Voice {
            name: "v".into(),
            inner: Some(Box::new(ZoomSelector::Tick {
                range: BarRange { start: 0, end: 4 },
            })),
        });
        round_trip(&ZoomSelector::Phrase { name: "p".into() });
        round_trip(&ZoomSelector::Tick {
            range: BarRange { start: 0, end: 4 },
        });
        round_trip(&ZoomSelector::Cycle {
            range: BarRange { start: 0, end: 4 },
        });
    }

    // ===== Top-level Program =====

    #[test]
    fn program_round_trips() {
        round_trip(&Program {
            statements: vec![
                Stmt::Directive {
                    span: Span::default(),
                    name: "@bpm".into(),
                    value: ident("128"),
                },
                Stmt::ExportDecl {
                    span: Span::default(),
                    names: vec!["a".into()],
                },
            ],
        });
    }

    // ===== Tag-string invariants =====

    #[test]
    fn stmt_tag_strings_are_stable() {
        let s = Stmt::Directive {
            span: Span::default(),
            name: "@bpm".into(),
            value: ident("1"),
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"stmt\":\"directive\""));
    }

    #[test]
    fn stmt_input_round_trips() {
        round_trip(&Stmt::InputDecl {
            span: Span::default(),
            name: "keys".into(),
            port: "IAC Driver Bus 1".into(),
            channel: Some(1),
        });
        round_trip(&Stmt::InputDecl {
            span: Span::default(),
            name: "pads".into(),
            port: "Push 2".into(),
            channel: None,
        });
    }

    #[test]
    fn stmt_route_round_trips() {
        round_trip(&Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "keys".into(),
            filter: RouteFilter::Any,
            target: RouteTarget::Bus {
                name: "lead".into(),
            },
        });
        round_trip(&Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "keys".into(),
            filter: RouteFilter::Cc {
                number: 1,
                channel: Some(1),
            },
            target: RouteTarget::Param {
                host: "lead".into(),
                name: "Filter Frequency".into(),
            },
        });
        round_trip(&Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Cc {
                number: 113,
                channel: None,
            },
            target: RouteTarget::Command {
                name: "play".into(),
            },
        });
        round_trip(&Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Note {
                range: Some((36, 36)),
                channel: Some(16),
            },
            target: RouteTarget::Scene { index: 0 },
        });
        round_trip(&Stmt::RouteDecl {
            mapping: None,
            span: Span::default(),
            source: "pads".into(),
            filter: RouteFilter::Note {
                range: Some((36, 48)),
                channel: None,
            },
            target: RouteTarget::LaunchClip {
                track: "kick".into(),
                scene: 0,
            },
        });
    }

    #[test]
    fn expr_tag_strings_are_stable() {
        let json = serde_json::to_string(&ident("x")).unwrap();
        assert!(json.contains("\"form\":\"ident\""));
    }
}
