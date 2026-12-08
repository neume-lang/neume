//! Package-aware elaboration, structural type checking, expansion, and linting.
//!
//! Parsing deliberately knows nothing about chords, modes, strokes, rhythmic
//! cycles, or any other musical domain.  This module is the next compiler
//! phase: it resolves explicit package imports against a frozen public
//! registry, elaborates generic expressions into qualified core terms, checks
//! their structural sorts before scheduling, and emits stable expansion text
//! plus a source-to-core identity map.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use neume_package::{
    ComponentContract, ComponentKind, ComponentRequest, PackageContract, PackageId, PackageValue,
    PackageVersion, RegistrySnapshot, StableKey,
};
use neume_transform::FocusName;
use serde::{Deserialize, Serialize};

use crate::ast::{Expr, PackageUse, Program, Span, Stmt, TypeExpr, ValueParam};

/// A structurally inferred DSL type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DslType {
    /// Type could not yet be refined.
    Unknown,
    /// Unit value.
    Unit,
    /// Boolean value.
    Bool,
    /// Integral value.
    Integer,
    /// UTF-8 text. Text never acquires domain meaning implicitly.
    Text,
    /// Enum-like source symbol.
    Symbol,
    /// A type variable in an explicitly generic definition.
    Variable(String),
    /// Homogeneous list.
    List(Box<Self>),
    /// Heterogeneous product.
    Tuple(Vec<Self>),
    /// Closed structural record.
    Record(BTreeMap<String, Self>),
    /// A structural record with the specified fields and a named remainder.
    OpenRecord {
        /// Required fields, sorted by label.
        fields: BTreeMap<String, Self>,
        /// Universally quantified row variable.
        tail: String,
    },
    /// A tagged alternative drawn from a closed or extensible row.
    Variant {
        /// Payload type by label, with `Unit` for payload-free alternatives.
        alternatives: BTreeMap<String, Self>,
        /// Optional remainder inferred at each call.
        tail: Option<String>,
    },
    /// A playable score pattern prepared in the consuming voice's context.
    Pattern,
    /// A declared finite domain carried as a score value.
    Axis(Box<neume_structure::FiniteAxis>),
    /// A point of one nominal axis.
    Index(Box<neume_structure::FiniteAxis>),
    /// A total map between two nominal axes.
    IndexMap {
        /// Domain in declaration order.
        source: Box<neume_structure::FiniteAxis>,
        /// Codomain in declaration order.
        target: Box<neume_structure::FiniteAxis>,
    },
    /// An indexed family with one shared element type.
    Family {
        /// Index domain.
        axis: Box<neume_structure::FiniteAxis>,
        /// Type of each entry.
        item: Box<Self>,
    },
    /// A finite family whose entry types depend on the index.
    FamilyBy {
        /// Index domain.
        axis: Box<neume_structure::FiniteAxis>,
        /// Type of the entry at each label.
        slots: BTreeMap<String, Self>,
    },
    /// Package-defined object sort.
    Domain {
        /// Exact package identity and version.
        package: String,
        /// Stable object-sort key.
        sort: String,
    },
    /// First-class typed transform.
    Transform {
        /// Accepted source sort.
        source: Box<Self>,
        /// Produced target sort.
        target: Box<Self>,
    },
    /// First-class domain constraint.
    Constraint(Box<Self>),
    /// First-class deterministic choice policy.
    Policy(Box<Self>),
    /// First-class realizer from domain value to an implementation-defined
    /// result sort.
    Realizer {
        /// Accepted value sort.
        source: Box<Self>,
        /// Result sort.
        target: Box<Self>,
    },
    /// Checked request bundling a value, realizer, constraints, policy, and
    /// deterministic seed.
    RealizationRequest {
        /// Source domain sort.
        source: Box<Self>,
        /// Requested result sort.
        target: Box<Self>,
    },
    /// A reusable typed focus between a whole and one of its parts.
    Lens {
        /// Type read and updated by the lens.
        whole: Box<Self>,
        /// Type read from or replaced inside the whole.
        part: Box<Self>,
    },
    /// Generic function.
    Function {
        /// Parameter types.
        parameters: Vec<Self>,
        /// Result type.
        result: Box<Self>,
        /// Authored requests performed when the function is called.
        #[serde(default, skip_serializing_if = "EffectRow::is_empty")]
        row: EffectRow,
    },
    /// An effect interface parameter bound to a nominal identity at a call.
    EffectInstance {
        /// Declared operation interface.
        interface: String,
        /// Identity of a concrete argument or a function's abstract parameter.
        identity: String,
    },
    /// A reusable handler for one instance.
    Handler {
        /// The instance removed when the handler is installed.
        instance: String,
        /// Optional concrete answer type, otherwise shared with the computation.
        answer: Option<Box<Self>>,
        /// Authored requests made by clauses outside the handler.
        row: EffectRow,
        /// Uncovered operations explicitly passed to the next handler.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        forward: BTreeSet<String>,
    },
    /// An ordered stack of handler types, outermost first.
    HandlerStack(Vec<Self>),
    /// Opaque answer type in a result-polymorphic handler clause.
    HandlerAnswer,
}

impl DslType {
    fn has_open_call_row(&self) -> bool {
        matches!(self, Self::Function { row, .. } if !row.tails.is_empty())
    }
}

impl fmt::Display for DslType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => formatter.write_str("_"),
            Self::Unit => formatter.write_str("Unit"),
            Self::Bool => formatter.write_str("Bool"),
            Self::Integer => formatter.write_str("Integer"),
            Self::Text => formatter.write_str("String"),
            Self::Symbol => formatter.write_str("Symbol"),
            Self::Pattern => formatter.write_str("Pattern"),
            Self::Axis(axis) => write!(formatter, "Axis[{}]", axis.name()),
            Self::Index(axis) => write!(formatter, "Index[{}]", axis.name()),
            Self::IndexMap { source, target } => {
                write!(formatter, "IndexMap[{}, {}]", source.name(), target.name())
            }
            Self::Family { axis, item } => write!(formatter, "Family[{}, {item}]", axis.name()),
            Self::FamilyBy { axis, slots } => write!(
                formatter,
                "FamilyBy[{}, {}]",
                axis.name(),
                Self::Record(slots.clone())
            ),
            Self::Variable(name) => formatter.write_str(name),
            Self::List(item) => write!(formatter, "List[{item}]"),
            Self::Tuple(items) => write!(
                formatter,
                "({})",
                items
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Record(fields) => write!(
                formatter,
                "{{{}}}",
                fields
                    .iter()
                    .map(|(name, ty)| format!("{name}: {ty}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::OpenRecord { fields, tail } => {
                let fields = fields
                    .iter()
                    .map(|(name, ty)| format!("{name}: {ty}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                if fields.is_empty() {
                    write!(formatter, "{{| {tail}}}")
                } else {
                    write!(formatter, "{{{fields} | {tail}}}")
                }
            }
            Self::Variant { alternatives, tail } => {
                let labels = alternatives
                    .iter()
                    .map(|(label, ty)| {
                        if *ty == Self::Unit {
                            label.clone()
                        } else {
                            format!("{label}: {ty}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                match tail {
                    Some(tail) if labels.is_empty() => write!(formatter, "<| {tail}>"),
                    Some(tail) => write!(formatter, "<{labels} | {tail}>"),
                    None => write!(formatter, "<{labels}>"),
                }
            }
            Self::Domain { package, sort } => write!(formatter, "{package}::{sort}"),
            Self::Lens { whole, part } => write!(formatter, "Lens[{whole}, {part}]"),
            Self::Transform { source, target } => {
                write!(formatter, "Transform[{source}, {target}]")
            }
            Self::Constraint(source) => write!(formatter, "Constraint[{source}]"),
            Self::Policy(source) => write!(formatter, "Policy[{source}]"),
            Self::Realizer { source, target } => write!(formatter, "Realizer[{source}, {target}]"),
            Self::RealizationRequest { source, target } => {
                write!(formatter, "RealizationRequest[{source}, {target}]")
            }
            Self::Function {
                parameters,
                result,
                row,
            } => {
                write!(
                    formatter,
                    "({}) -> {result}",
                    parameters
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )?;
                if !row.is_empty() {
                    write!(formatter, " {row}")?;
                }
                Ok(())
            }
            Self::EffectInstance { interface, .. } => write!(formatter, "Instance[{interface}]"),
            Self::Handler {
                instance,
                answer,
                row,
                forward,
            } => {
                write!(
                    formatter,
                    "Handler[{instance}, {}] {row}",
                    answer
                        .as_ref()
                        .map_or_else(|| "A".to_owned(), ToString::to_string)
                )?;
                if !forward.is_empty() {
                    write!(
                        formatter,
                        " forward [{}]",
                        forward.iter().cloned().collect::<Vec<_>>().join(", ")
                    )?;
                }
                Ok(())
            }
            Self::HandlerStack(layers) => write!(
                formatter,
                "HandlerStack[{}]",
                layers
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::HandlerAnswer => formatter.write_str("Answer"),
        }
    }
}

/// Coarse effect class visible in diagnostics and expansion.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum EffectClass {
    /// Total, deterministic, pure operation.
    Pure,
    /// May reject values in its declared source sort.
    Partial,
    /// Selects among multiple valid answers.
    Relational,
    /// Optimizes an objective.
    Optimizing,
    /// Consumes deterministic random state.
    Stochastic,
    /// Requires live interaction.
    Interactive,
    /// Operates over continuous time.
    Continuous,
    /// Package-declared capability not recognized as one of the standard
    /// classes.
    Capability(String),
    /// A request to a source-declared effect instance.
    Operation(String),
    /// A request that skips matching handler layers before it can be handled.
    MaskedOperation {
        /// Named instance requested by the computation.
        instance: String,
        /// Number of matching layers still to skip.
        layers: u16,
    },
    /// An unresolved, scoped remainder of authored requests.
    RowTail {
        /// Remainder name.
        name: String,
        /// Effect instances the remainder excludes.
        lacks: BTreeSet<String>,
    },
}

impl fmt::Display for EffectClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pure => formatter.write_str("pure"),
            Self::Partial => formatter.write_str("partial"),
            Self::Relational => formatter.write_str("relational"),
            Self::Optimizing => formatter.write_str("optimizing"),
            Self::Stochastic => formatter.write_str("stochastic"),
            Self::Interactive => formatter.write_str("interactive"),
            Self::Continuous => formatter.write_str("continuous"),
            Self::Capability(key) => formatter.write_str(key),
            Self::Operation(instance) => write!(formatter, "effect:{instance}"),
            Self::MaskedOperation { instance, layers } => {
                write!(formatter, "masked-effect:{instance}[{layers}]")
            }
            Self::RowTail { name, lacks } => write!(
                formatter,
                "effect-tail:{name}[{}]",
                lacks.iter().cloned().collect::<Vec<_>>().join(",")
            ),
        }
    }
}

/// Fully qualified, reproducible package component identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualifiedComponent {
    /// Canonical package id.
    pub package: String,
    /// Exact package version.
    pub version: PackageVersion,
    /// Stable component key.
    pub component: String,
    /// Selected theory dependencies.
    pub theories: Vec<String>,
    /// Selected model dependencies.
    pub models: Vec<String>,
    /// Public extension category.
    pub kind: ComponentKind,
    /// Human-readable package contract summary.
    pub summary: String,
}

impl fmt::Display for QualifiedComponent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}@{}::{}",
            self.package, self.version, self.component
        )
    }
}

/// One elaborated expression.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreExpr {
    /// Stable identity derived from canonical core content.
    pub id: String,
    /// Source provenance.
    pub span: Span,
    /// Inferred structural type.
    pub ty: DslType,
    /// Visible effect classes.
    pub effects: BTreeSet<EffectClass>,
    /// Elaborated form.
    pub form: CoreForm,
    /// Compile-time package value, when the expression is fully structural.
    pub value: Option<PackageValue>,
}

/// Elaborated core forms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum CoreForm {
    /// Portable literal.
    Literal(PackageValue),
    /// Prepared pairs of output and next state for a MIDI CC mapping.
    MidiCcTransitions(Vec<u8>),
    /// Bounded, typed performance macro compiled for live input.
    PerformanceMacro(PerformanceMacroTable),
    /// An outstanding goal in a draft.
    Hole(String),
    /// Local reference.
    Reference(String),
    /// Package component as a first-class value or invoked constructor.
    Component {
        /// Exact public component.
        identity: QualifiedComponent,
        /// Positional arguments.
        arguments: Vec<CoreExpr>,
        /// Canonically sorted named arguments.
        parameters: BTreeMap<String, CoreExpr>,
    },
    /// Ordered list.
    List(Vec<CoreExpr>),
    /// Structural record.
    Record(BTreeMap<String, CoreExpr>),
    /// Read one statically known record field.
    Project {
        /// Record expression.
        record: Box<CoreExpr>,
        /// Label to read.
        field: String,
    },
    /// Replace existing fields while retaining the rest of a record.
    UpdateRecord {
        /// Original record expression.
        record: Box<CoreExpr>,
        /// Replacement values by label.
        fields: BTreeMap<String, CoreExpr>,
    },
    /// Integer arithmetic and comparisons evaluated during preparation.
    IntegerOp {
        /// Checked operator spelling.
        operator: String,
        /// Left operand.
        left: Box<CoreExpr>,
        /// Right operand.
        right: Box<CoreExpr>,
    },
    /// Apply a transform to a value.
    Apply {
        /// Input value.
        value: Box<CoreExpr>,
        /// Typed transform.
        transform: Box<CoreExpr>,
    },
    /// Sequential transform composition.
    Sequential {
        /// First transform.
        first: Box<CoreExpr>,
        /// Second transform.
        second: Box<CoreExpr>,
    },
    /// Parallel transform composition.
    Parallel {
        /// Left transform.
        left: Box<CoreExpr>,
        /// Right transform.
        right: Box<CoreExpr>,
    },
    /// Lawful structural focus reference.
    Focus {
        /// Focus name validated by the transform abstraction.
        name: FocusName,
        /// Exact certified model key expected to own the optic.
        model: String,
        /// Focused inner transform.
        transform: Box<CoreExpr>,
    },
    /// Explicit local theory/model selection.
    Context {
        /// Selected theory.
        theory: Option<String>,
        /// Selected model.
        model: Option<String>,
        /// Inner expression.
        value: Box<CoreExpr>,
    },
    /// Checked realization request.
    Realize {
        /// Domain value.
        value: Box<CoreExpr>,
        /// Selected realizer.
        realizer: Box<CoreExpr>,
        /// Optional policy.
        policy: Option<Box<CoreExpr>>,
        /// Constraints.
        constraints: Vec<CoreExpr>,
        /// Deterministic seed.
        seed: u64,
    },
    /// Local generic function.
    Function {
        /// Parameters with inferred/declared types.
        parameters: Vec<(String, DslType)>,
        /// Elaborated body.
        body: Box<CoreExpr>,
    },
    /// Local function invocation.
    Call {
        /// Function name.
        function: String,
        /// Arguments.
        arguments: Vec<CoreExpr>,
        /// Visible instances after specializing an open function at this call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible: Option<BTreeSet<String>>,
    },
    /// Call an expression of function type.
    Invoke {
        /// Expression producing the function.
        callee: Box<CoreExpr>,
        /// Positional inputs.
        arguments: Vec<CoreExpr>,
        /// Visible instances after specializing an open function at this call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible: Option<BTreeSet<String>>,
    },
    /// Request an operation from the nearest handler for the instance.
    Perform {
        /// Effect instance.
        instance: String,
        /// Operation within the instance.
        operation: String,
        /// Checked positional arguments.
        arguments: Vec<CoreExpr>,
    },
    /// Bypass one enclosing handler layer for each matching request in a body.
    Mask {
        /// The named instance to mask.
        instance: String,
        /// Delimited computation whose requests are masked.
        body: Box<CoreExpr>,
    },
    /// Create a fresh instance for each evaluation of this body.
    WithInstance {
        /// Compiler-assigned lexical identity.
        instance: String,
        /// Operation interface used at the binder.
        interface: String,
        /// Computation in the lexical scope of the instance.
        body: Box<CoreExpr>,
    },
    /// Reference to a named effect instance passed to a function.
    InstanceRef(String),
    /// Handle an instance while evaluating a computation.
    Handle {
        /// Handled effect instance.
        instance: String,
        /// One typed function per operation.
        clauses: BTreeMap<String, CoreExpr>,
        /// Named instances in an open clause row at installation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible: Option<BTreeSet<String>>,
        /// Computation evaluated under the handler.
        body: Box<CoreExpr>,
    },
    /// An explicitly resuming reusable handler.
    HandlerValue {
        /// Handled instance.
        instance: String,
        /// One explicit clause for each operation.
        clauses: BTreeMap<String, CoreExpr>,
        /// Initial state supplied when the handler is installed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<Box<CoreExpr>>,
        /// Maximum resumptions in a clause, checked per request.
        #[serde(
            default = "checked_effects::one_shot",
            skip_serializing_if = "checked_effects::is_one_shot"
        )]
        resumes: u8,
        /// Operations this layer explicitly passes to an enclosing handler.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        forward: BTreeSet<String>,
    },
    /// Call a host-installed foreign operation with typed portable data.
    ForeignCall {
        /// Stable provider attachment key.
        provider: StableKey,
        /// Stable handler key within the provider.
        handler: StableKey,
        /// Operation implemented by the attachment.
        operation: String,
        /// Promised result of the operation.
        result: DslType,
        /// Checked portable arguments.
        arguments: Vec<CoreExpr>,
    },
    /// Construct an ordered stack from handlers and existing stacks.
    ComposeHandlers(Vec<CoreExpr>),
    /// Install a reusable handler around a computation.
    HandleWith {
        /// Handler evaluated before the computation.
        handler: Box<CoreExpr>,
        /// Delimited computation.
        body: Box<CoreExpr>,
        /// Per-layer clause visibility in stack order, empty when all rows are closed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        visible: Vec<Option<BTreeSet<String>>>,
    },
    /// Resume the immediately enclosing operation clause once.
    Resume(Box<CoreExpr>),
    /// Resume with a branch-local replacement for the handler state.
    ResumeWith {
        /// Value returned to the suspended operation.
        value: Box<CoreExpr>,
        /// State installed for this branch.
        state: Box<CoreExpr>,
    },
    /// Bind the selected parts of a value in a local scope.
    Bind {
        /// Irrefutable binding pattern.
        pat: crate::MatchPattern,
        /// Value evaluated before the new names enter scope.
        value: Box<CoreExpr>,
        /// Expression in the new scope.
        body: Box<CoreExpr>,
    },
    /// Select the first matching case whose guard succeeds.
    Select {
        /// Value examined by every case.
        value: Box<CoreExpr>,
        /// Cases in source order.
        cases: Vec<CoreCase>,
    },
    /// Inject one tagged alternative.
    Variant {
        /// Alternative label.
        label: String,
        /// Optional payload.
        payload: Option<Box<CoreExpr>>,
    },
    /// A mini-notation pattern prepared under the consuming voice's context.
    ScorePattern(String),
    /// A prepared call into the score's pattern-transform registry.
    ScoreTransform {
        /// Registered name.
        name: String,
        /// Positional settings.
        arguments: Vec<CoreExpr>,
    },
    /// Bounded operation over a checked finite domain.
    Finite {
        /// Operation to reduce during score preparation.
        operation: FiniteOp,
        /// Operands with their nominal index types.
        arguments: Vec<CoreExpr>,
    },
}

/// Operations on finite axes and indexed values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FiniteOp {
    /// Construct a table in declaration order.
    Family,
    /// Construct a total map from the ordered images.
    Map,
    /// Read a family entry or a map image.
    Lookup,
    /// Pull an indexed family back along a map.
    Reindex,
    /// Follow an index map with another map.
    ComposeMaps,
    /// Apply a function to each point of an axis.
    Tabulate,
    /// Expose the zero-based position of a point.
    Ordinal,
    /// Build a bar of equal subdivisions from a degree family.
    DegreeGrid,
}

/// One checked case of a structural selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreCase {
    /// Pattern to test against the scrutinee.
    pub pat: crate::MatchPattern,
    /// Optional condition in the case's scope.
    pub guard: Option<CoreExpr>,
    /// Value produced by the selected case.
    pub body: CoreExpr,
}

/// Mapping from source ranges to stable core identities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCoreIdentity {
    /// Source range.
    pub source: Span,
    /// Stable core id.
    pub core_id: String,
}

/// One domain-aware compile diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileDiagnostic {
    /// Stable machine-readable code.
    pub code: Box<str>,
    /// Primary source range.
    pub primary: Span,
    /// Human-readable problem statement.
    pub message: Box<str>,
    /// Package/component applicability, when relevant.
    pub applicability: Option<Box<str>>,
    /// Concrete corrective action.
    pub remediation: Option<Box<str>>,
    /// Expanded core secondary view, when a partial term exists.
    pub expanded_core: Option<Box<str>>,
}

impl fmt::Display for CompileDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)?;
        if let Some(applicability) = &self.applicability {
            write!(formatter, "\n  applies to: {applicability}")?;
        }
        if let Some(remediation) = &self.remediation {
            write!(formatter, "\n  help: {remediation}")?;
        }
        if let Some(core) = &self.expanded_core {
            write!(formatter, "\n  expanded: {core}")?;
        }
        Ok(())
    }
}

/// Conservative source lint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileLint {
    /// Stable lint key.
    pub code: String,
    /// Source range.
    pub span: Span,
    /// Explanation.
    pub message: String,
    /// Known package abstraction that can replace the low-level spelling.
    pub abstraction: QualifiedComponent,
}

/// A fully elaborated program.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandedProgram {
    /// Exact imported packages.
    pub packages: Vec<(String, PackageVersion, String)>,
    /// Elaborated definitions in source order.
    pub definitions: Vec<(String, CoreExpr)>,
    /// Source-to-core identities.
    pub identities: Vec<SourceCoreIdentity>,
    /// Conservative lints.
    pub lints: Vec<CompileLint>,
    /// Outstanding goals, available to tooling while editing a draft.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleGoal>,
    /// Finite effect law checks that passed with this provider snapshot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub law_checks: Vec<EffectLawReport>,
    /// Finite lens law checks passed during preparation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lens_checks: Vec<LensLawReport>,
}

/// Evidence for one named lens on the supplied finite domains.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LensLawReport {
    /// Named lens.
    pub lens: String,
    /// Number of candidate wholes.
    pub wholes: usize,
    /// Number of candidate replacement parts.
    pub parts: usize,
    /// Total GetPut, PutGet, and PutPut comparisons.
    pub cases: usize,
    /// Stable identity of the two ordered domains.
    pub domain_id: String,
}

/// The scope of one successful finite handler law check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectLawReport {
    /// Qualified law name.
    pub law: String,
    /// Selected handler, stack, or factory.
    pub handler: String,
    /// First observation.
    pub left: String,
    /// Second observation.
    pub right: String,
    /// Number of input assignments checked.
    pub cases: usize,
    /// Stable identity of the ordered input domains.
    pub domain_id: String,
}

/// The expected type and bindings visible at one expression hole.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HoleGoal {
    /// Name written after `?`.
    pub name: String,
    /// Source range of this occurrence.
    pub span: Span,
    /// Required type of its replacement.
    pub expected: DslType,
    /// Names and types in scope at the hole.
    pub bindings: BTreeMap<String, DslType>,
}

impl fmt::Display for HoleGoal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "?{} : {}", self.name, self.expected)?;
        if !self.bindings.is_empty() {
            let visible = self
                .bindings
                .iter()
                .map(|(name, ty)| format!("{name} : {ty}"))
                .collect::<Vec<_>>()
                .join(", ");
            write!(formatter, " (in scope: {visible})")?;
        }
        Ok(())
    }
}

impl ExpandedProgram {
    /// Reject draft goals before playback or export of an executable core.
    pub fn require_complete(&self) -> Result<(), Vec<CompileDiagnostic>> {
        if self.holes.is_empty() {
            return Ok(());
        }
        Err(self
            .holes
            .iter()
            .map(|goal| {
                CompileDiagnostic::new("dsl.unfilled-hole", goal.span, goal.to_string())
                    .with_remediation("fill this hole before preparing the score")
            })
            .collect())
    }

    /// Stable, implementation-independent semantic expansion.
    ///
    /// Source coordinates are intentionally excluded: formatting may move an
    /// expression without changing the elaborated term or its identity. Use
    /// [`Self::annotated`] when a presentation-oriented source-to-core map is
    /// required alongside this canonical form.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut lines = Vec::new();
        for (package, version, alias) in &self.packages {
            lines.push(format!("use {package}@{version} as {alias}"));
        }
        for (name, expression) in &self.definitions {
            lines.push(format!(
                "def {name} : {} = {}",
                expression.ty,
                expression.canonical()
            ));
        }
        lines.extend(self.lens_checks.iter().map(|check| {
            format!(
                "checked lens {} ({} wholes, {} parts, {} cases, {})",
                check.lens, check.wholes, check.parts, check.cases, check.domain_id
            )
        }));
        lines.extend(self.law_checks.iter().map(|check| {
            format!(
                "checked law {} using {}: {} == {} ({} cases, {})",
                check.law, check.handler, check.left, check.right, check.cases, check.domain_id
            )
        }));
        lines.join("\n")
    }

    /// Semantic expansion annotated with the current source-to-core map.
    ///
    /// Unlike [`Self::canonical`], this diagnostic view is expected to change
    /// when formatting moves source ranges. Core IDs remain stable and keep
    /// those presentation coordinates connected to the same semantic terms.
    #[must_use]
    pub fn annotated(&self) -> String {
        let mut lines = Vec::new();
        let canonical = self.canonical();
        if !canonical.is_empty() {
            lines.push(canonical);
        }
        let mut identities = self.identities.iter().collect::<Vec<_>>();
        identities.sort_by(|left, right| {
            (left.source.start, left.source.end, left.core_id.as_str()).cmp(&(
                right.source.start,
                right.source.end,
                right.core_id.as_str(),
            ))
        });
        identities.dedup_by(|left, right| {
            left.source.start == right.source.start
                && left.source.end == right.source.end
                && left.core_id == right.core_id
        });
        lines.extend(identities.into_iter().map(|identity| {
            format!(
                "source[{}..{}] => {}",
                identity.source.start, identity.source.end, identity.core_id
            )
        }));
        lines.join("\n")
    }
}

impl fmt::Display for ExpandedProgram {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.canonical())
    }
}

#[derive(Clone)]
struct ResolvedComponent {
    identity: QualifiedComponent,
    contract: ComponentContract,
    key: StableKey,
}

#[derive(Clone)]
struct PackageBinding {
    id: PackageId,
    version: PackageVersion,
}

#[derive(Clone)]
struct Binding {
    ty: DslType,
    core: Option<CoreExpr>,
    origin: String,
}

/// Package-aware control-side compiler.
pub struct Compiler<'registry> {
    registry: &'registry RegistrySnapshot,
    providers: &'registry crate::RuntimeProviders,
    packages: BTreeMap<String, PackageBinding>,
    exposed: BTreeMap<String, ResolvedComponent>,
    signatures: BTreeMap<String, DslType>,
    bindings: BTreeMap<String, Binding>,
    identities: Vec<SourceCoreIdentity>,
    lints: Vec<CompileLint>,
    holes: Vec<HoleGoal>,
    definitions: BTreeMap<String, CoreExpr>,
    scope: Option<modules::Scope>,
    typed_modules: modules::ModuleTable,
    axes: BTreeMap<String, neume_structure::FiniteAxis>,
    checked_effects: checked_effects::Interfaces,
    scoped_instances: BTreeMap<String, checked_effects::ScopedInstance>,
    next_effect_instance: usize,
    effect_rows: BTreeMap<String, EffectRow>,
    resumption: Option<checked_effects::ResumptionType>,
}

#[path = "axes.rs"]
mod axes;
#[path = "checked_effects.rs"]
mod checked_effects;
#[path = "effect_rows.rs"]
mod effect_rows;
pub use effect_rows::EffectRow;
#[path = "effect_laws.rs"]
mod effect_laws;
#[path = "lenses.rs"]
mod lenses;
pub(crate) use lenses::is_lens_call;
#[path = "performance.rs"]
mod performance;
pub(crate) use performance::prepared_macros;
pub use performance::{MAX_PERFORMANCE_GESTURES, MAX_PERFORMANCE_LANES, PerformanceMacroTable};
#[path = "typed_modules.rs"]
mod modules;
#[path = "reduce.rs"]
mod reduce;
#[path = "rows.rs"]
mod rows;
#[path = "value_forms.rs"]
mod value_forms;
pub(crate) use checked_effects::{
    MAX_HANDLER_LAYERS, has_checked_declaration, midi_cc_maps, midi_cc_transitions,
    valid_cc_transitions,
};
pub(crate) use reduce::prepare_score_terms;
use rows::{Substitutions, record_fields, substitute, types_compatible, unify};
pub(crate) use value_forms::score_use_name;

impl<'registry> Compiler<'registry> {
    /// Compile against one immutable, validated registry snapshot.
    #[must_use]
    pub fn new(registry: &'registry RegistrySnapshot) -> Self {
        Self {
            registry,
            providers: &crate::runtime_providers::EMPTY_PROVIDERS,
            packages: BTreeMap::new(),
            exposed: BTreeMap::new(),
            signatures: BTreeMap::new(),
            bindings: BTreeMap::new(),
            identities: Vec::new(),
            lints: Vec::new(),
            holes: Vec::new(),
            definitions: BTreeMap::new(),
            scope: None,
            typed_modules: modules::ModuleTable::default(),
            axes: BTreeMap::new(),
            checked_effects: BTreeMap::new(),
            scoped_instances: BTreeMap::new(),
            next_effect_instance: 0,
            effect_rows: BTreeMap::new(),
            resumption: None,
        }
    }

    /// Use the runtime provider bindings explicitly attached by the host.
    #[must_use]
    pub fn with_runtime_providers(mut self, providers: &'registry crate::RuntimeProviders) -> Self {
        self.providers = providers;
        self
    }

    /// Resolve imports, infer/check every generic definition, and produce a
    /// stable executable expansion.
    ///
    /// All errors are returned together in source order where possible.
    /// No scheduler or realizer is entered when elaboration fails.
    pub fn elaborate(
        mut self,
        program: &Program,
    ) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
        let mut diagnostics = Vec::new();

        for statement in &program.statements {
            if let Stmt::UseDecl(package_use) = statement
                && let Err(diagnostic) = self.import(package_use)
            {
                diagnostics.push(diagnostic);
            }
        }
        self.declare_axes(program, &mut diagnostics);
        self.declare_effects(program, &mut diagnostics);
        for statement in &program.statements {
            if let Stmt::TypeSignatureDecl {
                span,
                name,
                annotation,
                effects,
                effect_tail,
            } = statement
            {
                if let Some(row) = effects
                    && let Err(error) =
                        self.declare_effect_row(name, row, effect_tail.as_ref(), *span)
                {
                    diagnostics.push(error);
                }
                match self.resolve_type(annotation) {
                    Ok(ty) => {
                        if self.signatures.insert(name.clone(), ty).is_some() {
                            diagnostics.push(CompileDiagnostic::new(
                                "dsl.duplicate-signature",
                                *span,
                                format!("`{name}` has more than one type signature"),
                            ));
                        }
                    }
                    Err(diagnostic) => diagnostics.push(diagnostic),
                }
            }
            if let Stmt::ModuleSignatureDecl {
                span,
                name,
                members,
            } = statement
                && let Err(error) = self.declare_module_signature(name, members, *span)
            {
                diagnostics.push(error);
            }
        }

        let mut definitions = Vec::new();
        for statement in &program.statements {
            if let Some(result) = self.elaborate_module(statement) {
                match result {
                    Ok(items) => definitions.extend(items),
                    Err(error) => diagnostics.push(error),
                }
                continue;
            }
            let outcome = match statement {
                Stmt::ValueDecl {
                    span,
                    name,
                    params,
                    value,
                } => self.compile_definition(name, params, value, *span),
                _ => continue,
            };
            match outcome {
                Ok((name, core)) => definitions.push((name, core)),
                Err(diagnostic) => diagnostics.push(diagnostic),
            }
        }

        self.validate_elaborators(program, &mut diagnostics);
        let mut score_uses = BTreeMap::new();
        for statement in &program.statements {
            if let Stmt::VoiceDecl { body, span, .. }
            | Stmt::InlineVoiceDecl { body, span, .. }
            | Stmt::OnCueDecl { body, span, .. }
            | Stmt::LetDecl {
                value: body, span, ..
            } = statement
                && let Err(error) =
                    self.compile_score_uses(body, &DslType::Pattern, *span, &mut score_uses)
            {
                diagnostics.push(error);
            }
        }
        definitions.extend(score_uses);

        if program.statements.iter().any(score_has_hole) {
            for statement in &program.statements {
                if let Err(error) = self.score_holes(statement) {
                    diagnostics.push(error);
                }
            }
        }
        let prior_diagnostics = diagnostics.len();
        let law_checks = if diagnostics.is_empty() && self.holes.is_empty() {
            self.check_effect_laws(program, &mut diagnostics)
        } else {
            Vec::new()
        };
        let lens_checks = if diagnostics.is_empty() && self.holes.is_empty() {
            self.check_lens_laws(program, &mut diagnostics)
        } else {
            Vec::new()
        };
        if prior_diagnostics == diagnostics.len() {
            self.compile_midi_routes(program, &mut definitions, &mut diagnostics);
        }
        if diagnostics.is_empty() && self.holes.is_empty() {
            self.compile_performance_macros(program, &mut definitions, &mut diagnostics);
        }

        if diagnostics.is_empty() {
            self.holes
                .sort_by_key(|goal| (goal.span.start, goal.span.end));
            self.holes.dedup_by(|left, right| {
                (left.span.start, left.span.end) == (right.span.start, right.span.end)
                    && left.name == right.name
            });
            Ok(ExpandedProgram {
                packages: self
                    .packages
                    .iter()
                    .map(|(alias, binding)| {
                        (
                            binding.id.as_str().to_owned(),
                            binding.version,
                            alias.clone(),
                        )
                    })
                    .collect(),
                definitions,
                identities: self.identities,
                lints: self.lints,
                holes: self.holes,
                law_checks,
                lens_checks,
            })
        } else {
            Err(diagnostics)
        }
    }

    fn import(&mut self, package_use: &PackageUse) -> Result<(), CompileDiagnostic> {
        let package_text = package_use.package.join(".");
        let id = PackageId::new(package_text.clone()).map_err(|error| {
            CompileDiagnostic::new(
                "dsl.invalid-package",
                package_use.span,
                format!("invalid package id `{package_text}`: {error}"),
            )
        })?;
        let contract = self.registry.package(&id).ok_or_else(|| {
            let available = self
                .registry
                .projection()
                .packages
                .into_iter()
                .map(|package| package.id)
                .collect::<Vec<_>>()
                .join(", ");
            CompileDiagnostic::new(
                "dsl.package-not-installed",
                package_use.span,
                format!("package `{id}` is not installed in this registry snapshot"),
            )
            .with_applicability(format!("installed packages: {available}"))
            .with_remediation("install the exact package, or correct the `use` package id")
        })?;
        let alias = if package_use.alias.is_empty() {
            package_use
                .package
                .last()
                .cloned()
                .unwrap_or_else(|| package_text.clone())
        } else {
            package_use.alias.clone()
        };
        if let Some(previous) = self.packages.get(&alias) {
            return Err(CompileDiagnostic::new(
                "dsl.package-alias-collision",
                package_use.span,
                format!("package alias `{alias}` already denotes `{}`", previous.id),
            )
            .with_remediation("choose a distinct `as` alias"));
        }
        self.packages.insert(
            alias,
            PackageBinding {
                id: id.clone(),
                version: contract.version,
            },
        );

        for exposed in &package_use.exposing {
            let component = resolve_in_contract(contract, exposed).map_err(|candidates| {
                CompileDiagnostic::new(
                    "dsl.unknown-exposed-component",
                    package_use.span,
                    format!("package `{id}` does not expose an unambiguous `{exposed}`"),
                )
                .with_applicability(format!("package vocabulary: {}", candidates.join(", ")))
                .with_remediation("use a listed component name or keep it package-qualified")
            })?;
            let resolved = resolved_component(contract, component);
            if let Some(previous) = self.exposed.get(exposed) {
                return Err(CompileDiagnostic::new(
                    "dsl.exposed-name-collision",
                    package_use.span,
                    format!(
                        "`{exposed}` is exposed by both `{}` and `{}`",
                        previous.identity.package, id
                    ),
                )
                .with_remediation(
                    "remove one `exposing` entry and use both components by package qualifier",
                ));
            }
            self.exposed.insert(exposed.clone(), resolved);
        }
        Ok(())
    }

    fn resolve_type(&self, source: &TypeExpr) -> Result<DslType, CompileDiagnostic> {
        if source.path.as_slice() == ["Instance"] && !source.arguments.is_empty() {
            return Err(checked_effects::instance_parameter(source.span));
        }
        if source.effects.is_some() && source.path.as_slice() != ["Function"] {
            return Err(CompileDiagnostic::new(
                "dsl.effect-row-type",
                source.span,
                "only Function types carry an effect row",
            ));
        }
        if let Some(row) = source.row.as_ref().or(source.variant.as_deref()) {
            let mut fields = BTreeMap::new();
            for field in &row.fields {
                let ty = self.resolve_type(&field.annotation)?;
                if fields.insert(field.name.clone(), ty).is_some() {
                    return Err(CompileDiagnostic::new(
                        "dsl.duplicate-field",
                        field.annotation.span,
                        format!("type repeats label `{}`", field.name),
                    ));
                }
            }
            if source.variant.is_some() {
                return Ok(DslType::Variant {
                    alternatives: fields,
                    tail: row.tail.clone(),
                });
            }
            return Ok(match &row.tail {
                Some(tail) => DslType::OpenRecord {
                    fields,
                    tail: tail.clone(),
                },
                None => DslType::Record(fields),
            });
        }
        let name = source.path.join(".");
        if let Some(ty) = self.resolve_finite_type(&name, &source.arguments, source.span) {
            return ty;
        }
        let arguments = source
            .arguments
            .iter()
            .map(|argument| self.resolve_type(argument))
            .collect::<Result<Vec<_>, _>>()?;
        let arity = |expected: usize| {
            if arguments.len() == expected {
                Ok(())
            } else {
                Err(CompileDiagnostic::new(
                    "dsl.type-arity",
                    source.span,
                    format!(
                        "`{name}` expects {expected} type argument(s), found {}",
                        arguments.len()
                    ),
                ))
            }
        };
        match name.as_str() {
            "Unit" => {
                arity(0)?;
                Ok(DslType::Unit)
            }
            "Bool" => {
                arity(0)?;
                Ok(DslType::Bool)
            }
            "Integer" => {
                arity(0)?;
                Ok(DslType::Integer)
            }
            "String" => {
                arity(0)?;
                Ok(DslType::Text)
            }
            "Symbol" => {
                arity(0)?;
                Ok(DslType::Symbol)
            }
            "Pattern" => {
                arity(0)?;
                Ok(DslType::Pattern)
            }
            "Function" if !arguments.is_empty() => {
                let mut parameters = arguments;
                let result = Box::new(parameters.pop().expect("at least the result type"));
                let row = source
                    .effects
                    .as_ref()
                    .map(|row| {
                        self.resolve_effect_row(&row.instances, row.tail.as_ref(), source.span)
                    })
                    .transpose()?
                    .unwrap_or_default();
                Ok(DslType::Function {
                    parameters,
                    result,
                    row,
                })
            }
            "Function" => Err(CompileDiagnostic::new(
                "dsl.type-arity",
                source.span,
                "Function requires the result type after any parameter types",
            )),
            "List" => {
                arity(1)?;
                Ok(DslType::List(Box::new(arguments[0].clone())))
            }
            "Tuple" if arguments.len() >= 2 => Ok(DslType::Tuple(arguments)),
            "Lens" => {
                arity(2)?;
                Ok(DslType::Lens {
                    whole: Box::new(arguments[0].clone()),
                    part: Box::new(arguments[1].clone()),
                })
            }
            "Transform" => {
                arity(2)?;
                Ok(DslType::Transform {
                    source: Box::new(arguments[0].clone()),
                    target: Box::new(arguments[1].clone()),
                })
            }
            "Constraint" => {
                arity(1)?;
                Ok(DslType::Constraint(Box::new(arguments[0].clone())))
            }
            "Policy" => {
                arity(1)?;
                Ok(DslType::Policy(Box::new(arguments[0].clone())))
            }
            "Realizer" => {
                arity(2)?;
                Ok(DslType::Realizer {
                    source: Box::new(arguments[0].clone()),
                    target: Box::new(arguments[1].clone()),
                })
            }
            "RealizationRequest" => {
                arity(2)?;
                Ok(DslType::RealizationRequest {
                    source: Box::new(arguments[0].clone()),
                    target: Box::new(arguments[1].clone()),
                })
            }
            _ if source.path.len() == 1 && arguments.is_empty() => Ok(DslType::Variable(name)),
            _ => self.resolve_domain_type(source, &name, &arguments),
        }
    }

    fn resolve_domain_type(
        &self,
        source: &TypeExpr,
        name: &str,
        arguments: &[DslType],
    ) -> Result<DslType, CompileDiagnostic> {
        if !arguments.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.domain-type-arity",
                source.span,
                format!("package object sort `{name}` does not accept host type arguments"),
            ));
        }
        let Some((alias, local)) = source.path.split_first() else {
            return Err(CompileDiagnostic::new(
                "dsl.unknown-type",
                source.span,
                "empty type path",
            ));
        };
        let package = self.packages.get(alias).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.unqualified-domain-type",
                source.span,
                format!("domain type `{name}` is not qualified by an imported package"),
            )
            .with_remediation("write `package_alias.ObjectSort` after an explicit `use`")
        })?;
        let contract = self
            .registry
            .package(&package.id)
            .expect("imported package remains in immutable snapshot");
        let local = local.join(".");
        let candidates = contract
            .vocabulary
            .object_sorts
            .iter()
            .filter(|sort| local_name(sort.key.as_str()).eq_ignore_ascii_case(&local))
            .collect::<Vec<_>>();
        if candidates.len() != 1 {
            return Err(CompileDiagnostic::new(
                "dsl.unknown-domain-type",
                source.span,
                format!(
                    "`{local}` is not an unambiguous object sort in `{}`",
                    package.id
                ),
            )
            .with_applicability(format!(
                "object sorts: {}",
                contract
                    .vocabulary
                    .object_sorts
                    .iter()
                    .map(|sort| sort.key.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .with_remediation("select one of the package's declared object sorts"));
        }
        Ok(DslType::Domain {
            package: format!("{}@{}", package.id, package.version),
            sort: candidates[0].key.as_str().to_owned(),
        })
    }

    fn compile_definition(
        &mut self,
        name: &str,
        params: &[ValueParam],
        value: &Expr,
        span: Span,
    ) -> Result<(String, CoreExpr), CompileDiagnostic> {
        let declared = self
            .signatures
            .get(name)
            .cloned()
            .or_else(|| self.elaborator_signature(name));
        let core = if let Some(core) = self.axis_definition(name, params, value, span) {
            core
        } else if params.is_empty() {
            self.compile_expected(value, span, declared.as_ref())?
        } else {
            self.compile_function(params, value, span, declared.as_ref())?
        };
        self.check_definition_effects(name, &core, span)?;
        self.finish_binding(name, core, span)
    }

    fn compile_function(
        &mut self,
        params: &[ValueParam],
        value: &Expr,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let instances = self.instance_parameters(params)?;
        let shadowed = instances
            .iter()
            .map(|(name, instance)| {
                (
                    name.clone(),
                    self.scoped_instances.insert(name.clone(), instance.clone()),
                )
            })
            .collect::<Vec<_>>();
        let outcome = self.compile_function_body(params, value, span, expected, &instances);
        for (name, previous) in shadowed {
            if let Some(previous) = previous {
                self.scoped_instances.insert(name, previous);
            } else {
                self.scoped_instances.remove(&name);
            }
        }
        outcome
    }

    fn compile_function_body(
        &mut self,
        params: &[ValueParam],
        value: &Expr,
        span: Span,
        expected: Option<&DslType>,
        instances: &BTreeMap<String, checked_effects::ScopedInstance>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let (expected_parameters, expected_result) = match expected {
            Some(DslType::Function {
                parameters, result, ..
            }) => (
                parameters.as_slice(),
                (!matches!(result.as_ref(), DslType::Unknown)).then_some(result.as_ref()),
            ),
            _ => (&[][..], None),
        };
        let mut seen = BTreeSet::new();
        let parameter_types = params
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                if !seen.insert(&parameter.name) {
                    return Err(CompileDiagnostic::new(
                        "dsl.duplicate-parameter",
                        span,
                        format!("parameter `{}` is repeated", parameter.name),
                    ));
                }
                let ty = if let Some(instance) = instances.get(&parameter.name) {
                    DslType::EffectInstance {
                        identity: instance.identity.clone(),
                        interface: instance.interface.clone(),
                    }
                } else {
                    parameter.annotation.as_ref().map_or_else(
                        || {
                            Ok(expected_parameters
                                .get(index)
                                .cloned()
                                .unwrap_or_else(|| DslType::Variable(parameter.name.clone())))
                        },
                        |annotation| self.resolve_type(annotation),
                    )?
                };
                Ok((parameter.name.clone(), ty))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let shadowed: Vec<_> = parameter_types
            .iter()
            .map(|(parameter, ty)| {
                (
                    parameter.clone(),
                    self.bindings.insert(
                        parameter.clone(),
                        Binding {
                            ty: ty.clone(),
                            core: None,
                            origin: match ty {
                                DslType::EffectInstance { identity, .. } => identity.clone(),
                                _ => local_origin(parameter),
                            },
                        },
                    ),
                )
            })
            .collect();
        let body = self.compile_expected(value, span, expected_result);
        for (parameter, previous) in shadowed {
            if let Some(previous) = previous {
                self.bindings.insert(parameter, previous);
            } else {
                self.bindings.remove(&parameter);
            }
        }
        let body = body?;
        let ty = DslType::Function {
            parameters: parameter_types.iter().map(|(_, ty)| ty.clone()).collect(),
            result: Box::new(body.ty.clone()),
            row: EffectRow::from_effects(&body.effects),
        };
        Ok(self.node(
            span,
            ty,
            body.effects
                .iter()
                .filter(|effect| {
                    !matches!(
                        effect,
                        EffectClass::Operation(_)
                            | EffectClass::MaskedOperation { .. }
                            | EffectClass::RowTail { .. }
                    )
                })
                .cloned()
                .collect(),
            CoreForm::Function {
                parameters: parameter_types,
                body: Box::new(body),
            },
            None,
        ))
    }

    fn finish_binding(
        &mut self,
        name: &str,
        core: CoreExpr,
        span: Span,
    ) -> Result<(String, CoreExpr), CompileDiagnostic> {
        if let Some(declared) = self.signatures.get(name)
            && !Self::definition_type_matches(declared, &core.ty)
        {
            return Err(CompileDiagnostic::new(
                "dsl.signature-mismatch",
                span,
                format!(
                    "`{name}` is declared as `{declared}` but elaborates to `{}`",
                    core.ty
                ),
            )
            .with_expanded_core(core.canonical())
            .with_remediation(
                "correct the signature, constructor qualification, or transform composition",
            ));
        }
        if self.bindings.contains_key(name) {
            return Err(CompileDiagnostic::new(
                "dsl.duplicate-definition",
                span,
                format!("`{name}` is defined more than once"),
            ));
        }
        let origin = self
            .scope
            .as_ref()
            .map_or_else(|| name.to_owned(), |scope| scope.qualify(name));
        self.definitions.insert(origin.clone(), core.clone());
        self.bindings.insert(
            name.to_owned(),
            Binding {
                ty: core.ty.clone(),
                core: Some(core.clone()),
                origin: origin.clone(),
            },
        );
        Ok((origin, core))
    }

    fn compile_expr(
        &mut self,
        source: &Expr,
        fallback: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        self.compile_expected(source, fallback, None)
    }

    fn compile_expected(
        &mut self,
        source: &Expr,
        fallback: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let span = source.span().unwrap_or(fallback);
        match source {
            Expr::Lambda { params, body, .. } => {
                let resumption = self.resumption.take();
                let outcome = self.compile_function(params, body, span, expected);
                self.resumption = resumption;
                let function = outcome?;
                checked_effects::require_handled(&function, "function value")?;
                Ok(function)
            }
            Expr::Perform { op, args } => self.compile_request(op, args, span),
            Expr::Invoke { callee, args, .. } => self.compile_invoke(callee, args, span),
            Expr::Variant { label, payload, .. } => self.compile_variant(label, payload.as_deref(), span, expected),
            Expr::Destructure { pat, value, body, .. } => self.compile_bind(pat, value, body, span, expected),
            Expr::WithInstance { name, interface, body, .. } => self.compile_scoped_instance(name, interface, body, span, expected),
            Expr::Let { name, value, body } => self.compile_bind(&crate::MatchPattern::Identifier { name: name.clone() }, value, body, span, expected),
            Expr::Match { scrutinee, cases } => self.compile_select(scrutinee, cases, span, expected),
            Expr::If { cond, then, otherwise } => self.compile_if(cond, then, otherwise, span, expected),
            Expr::Hole { name, annotation, .. } => self.compile_hole(name, annotation.as_ref(), span, expected),
            Expr::Number {
                value,
                is_float,
                unit,
            } if !*is_float && unit.is_empty() => Ok(self.literal(
                span,
                DslType::Integer,
                PackageValue::Integer(*value as i64),
            )),
            Expr::MiniString { source } if expected == Some(&DslType::Pattern) => Ok(self.node(
                span, DslType::Pattern, BTreeSet::new(), CoreForm::ScorePattern(source.clone()), None,
            )),
            Expr::StringLit { value } | Expr::MiniString { source: value } => Ok(self.literal(
                span,
                DslType::Text,
                PackageValue::Text(value.clone()),
            )),
            Expr::Symbol { name } => Ok(self.literal(
                span,
                DslType::Symbol,
                PackageValue::Text(name.clone()),
            )),
            Expr::Identifier { name, .. } => {
                if !self.bindings.contains_key(name) && !self.exposed.contains_key(name) {
                    if matches!(name.as_str(), "true" | "false") {
                        return Ok(self.compile_bool(name == "true", span));
                    }
                    if expected.is_some_and(value_forms::is_score_transform) && builtin_score_transform(name) {
                        return self.compile_score_transform(name, &[], &[], span);
                    }
                }
                self.compile_reference(std::slice::from_ref(name), span)
            }
            Expr::QualifiedIdent { parts, .. } => self.compile_reference(parts, span),
            Expr::FieldAccess { obj, field_name } => {
                if let Some(path) = expression_path(source)
                    && (self.bindings.contains_key(&path.join(".")) || self.module_namespace(&path[0]))
                {
                    return self.compile_reference(&path, span);
                }
                let record = self.compile_expr(obj, span)?;
                self.compile_projection(record, field_name, span)
            }
            Expr::Index { obj, index } => self.compile_index_lookup(obj, index, span),
            Expr::BinOp { op, left, right } if matches!(op.as_str(), "+" | "-" | "*" | "<" | "<=" | ">" | ">=" | "==" | "!=") => {
                let left = self.compile_expected(left, span, Some(&DslType::Integer))?;
                let right = self.compile_expected(right, span, Some(&left.ty))?;
                self.compile_integer_op(op, left, right, span)
            }
            Expr::Unary { op, operand } if op == "-" => {
                let value = self.compile_expected(operand, span, Some(&DslType::Integer))?;
                let zero = self.literal(span, DslType::Integer, PackageValue::Integer(0));
                self.compile_integer_op("-", zero, value, span)
            }
            Expr::Call {
                func,
                args,
                kwargs,
                ..
            } => {
                if func == "handle" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_handler(args, kwargs, span, expected);
                }
                if func == "mask" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_mask(args, kwargs, span, expected);
                }
                if func == "handler" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_handler_value(args, kwargs, span);
                }
                if func == "foreign_handler" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_foreign_handler(args, kwargs, span);
                }
                if func == "compose_handlers" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_handler_stack(args, kwargs, span);
                }
                if func == "resume" && (self.resumption.is_some() || (!self.bindings.contains_key(func) && !self.exposed.contains_key(func))) {
                    return self.compile_resume(args, kwargs, span);
                }
                if !self.bindings.contains_key(func) && !self.exposed.contains_key(func)
                    && is_lens_call(func)
                {
                    return self.compile_lens_call(func, args, kwargs, expected, span);
                }
                if !self.bindings.contains_key(func) && !self.exposed.contains_key(func)
                    && let Some(result) = self.compile_finite_call(func, args, kwargs, expected, span)
                {
                    return result;
                }
                if func == "update" && !self.bindings.contains_key(func) && !self.exposed.contains_key(func) {
                    return self.compile_record_update(args, kwargs, span);
                }
                if func == "focus" {
                    return self.compile_focus(args, kwargs, span);
                }
                if func == "context" {
                    return self.compile_context(args, kwargs, span);
                }
                if func == "realize" {
                    return self.compile_realize(args, kwargs, span);
                }
                let path = func.split('.').map(str::to_owned).collect::<Vec<_>>();
                let direct = self.bindings.get(func).map(|binding| binding.ty.clone());
                let projected = if direct.is_none() && path.len() > 1 && self.bindings.contains_key(&path[0]) {
                    Some(self.compile_reference(&path, span)?)
                } else {
                    None
                };
                let local = direct.or_else(|| projected.as_ref().map(|callee| callee.ty.clone()));
                if local.is_none() && !self.exposed.contains_key(func) && builtin_score_transform(func) {
                    return self.compile_score_transform(func, args, kwargs, span);
                }
                if local.is_none()
                    && let Some((module, member)) = func.split_once('.')
                    && self.module_namespace(module)
                {
                    return Err(unavailable_module_member(module, member, span));
                }
                let expected_arguments = match &local {
                    Some(DslType::Function { parameters, .. }) => parameters.as_slice(),
                    _ => &[],
                };
                let arguments = args
                    .iter()
                    .enumerate()
                    .map(|(index, argument)| self.compile_argument(argument, span, expected_arguments.get(index)))
                    .collect::<Result<Vec<_>, _>>()?;
                let parameters = kwargs
                    .iter()
                    .map(|argument| {
                        self.compile_expr(&argument.value, span)
                            .map(|value| (argument.key.clone(), value))
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                if let Some(callee) = projected {
                    return self.compile_invocation(callee, arguments, &parameters, span);
                }
                if local.is_none() && (path.len() > 1 || self.exposed.contains_key(func)) {
                    self.compile_component(&path, arguments, parameters, span)
                } else {
                    self.compile_local_call(func, arguments, &parameters, span)
                }
            }
            Expr::Pipe { left, right, .. } => {
                let pattern = expected == Some(&DslType::Pattern) || matches!(left.as_ref(), Expr::MiniString { .. });
                let value = self.compile_expected(left, span, pattern.then_some(&DslType::Pattern))?;
                let transform_type = value_forms::score_transform_type();
                let transform = self.compile_expected(right, span, (value.ty == DslType::Pattern).then_some(&transform_type))?;
                self.apply_transform(value, transform, span)
            }
            Expr::Compose { left, right } | Expr::Stack { left, right } => {
                let pattern = expected == Some(&DslType::Pattern) || matches!(left.as_ref(), Expr::MiniString { .. });
                let left = self.compile_expected(left, span, pattern.then_some(&DslType::Pattern))?;
                let right_type = (left.ty == DslType::Pattern || value_forms::is_score_transform(&left.ty)).then_some(&left.ty);
                let right = self.compile_expected(right, span, right_type)?;
                let sequential = matches!(source, Expr::Compose { .. });
                if left.ty == DslType::Pattern && right.ty == DslType::Pattern {
                    let effects = merged_effects([&left, &right]);
                    let (left, right) = (Box::new(left), Box::new(right));
                    let form = if sequential { CoreForm::Sequential { first: left, second: right } } else { CoreForm::Parallel { left, right } };
                    Ok(self.node(span, DslType::Pattern, effects, form, None))
                } else if sequential {
                    self.compose(left, right, span)
                } else {
                    self.parallel(left, right, span)
                }
            }
            Expr::ListExpr { items } => {
                let item_type = match expected { Some(DslType::List(item)) => Some(item.as_ref()), _ => None };
                let items = items
                    .iter()
                    .map(|item| self.compile_expected(item, span, item_type))
                    .collect::<Result<Vec<_>, _>>()?;
                self.compile_list(items, span)
            }
            Expr::TupleExpr { items } => {
                let expected_items = match expected { Some(DslType::Tuple(items)) => items.as_slice(), _ => &[] };
                let items = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| self.compile_expected(item, span, expected_items.get(index)))
                    .collect::<Result<Vec<_>, _>>()?;
                let ty = DslType::Tuple(items.iter().map(|item| item.ty.clone()).collect());
                let value = package_values(&items).map(PackageValue::List);
                let effects = merged_effects(&items);
                Ok(self.node(span, ty, effects, CoreForm::List(items), value))
            }
            Expr::RecordExpr { name, fields, .. } => {
                let mut checked = BTreeMap::new();
                for field in fields {
                    let field_type = expected.and_then(record_fields).and_then(|fields| fields.get(&field.key));
                    let value = self.compile_expected(&field.value, span, field_type)?;
                    if checked.insert(field.key.clone(), value).is_some() {
                        return Err(CompileDiagnostic::new("dsl.duplicate-field", span, format!("record repeats field `{}`", field.key)));
                    }
                }
                if name.is_empty() {
                    Ok(self.compile_record(checked, span))
                } else if self.resolve_component(name, span).is_ok() {
                    self.compile_component(name, Vec::new(), checked, span)
                } else {
                    Ok(self.compile_record(checked, span))
                }
            }
            _ => Err(CompileDiagnostic::new(
                "dsl.expression-not-structural",
                span,
                "this expression has no package-neutral structural elaboration",
            )
            .with_remediation(
                "use literals, records, lists, package components, typed transforms, focus, context, or realize",
            )),
        }
    }

    fn hole_goal(
        &mut self,
        name: &str,
        annotation: Option<&TypeExpr>,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<DslType, CompileDiagnostic> {
        let annotated = annotation
            .map(|source| self.resolve_type(source))
            .transpose()?;
        let expected = expected.filter(|ty| !matches!(ty, DslType::Unknown | DslType::Variable(_)));
        if let Some((annotation, expected)) = annotated.as_ref().zip(expected)
            && !types_compatible(expected, annotation)
        {
            return Err(CompileDiagnostic::new(
                "dsl.hole-type",
                span,
                format!("?{name} is annotated `{annotation}` but this position needs `{expected}`"),
            ));
        }
        let expected = annotated.or_else(|| expected.cloned()).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.hole-needs-type",
                span,
                format!("cannot infer a type for ?{name}"),
            )
            .with_remediation(format!(
                "write (?{name}: Type) or declare the type of its definition"
            ))
        })?;
        self.holes.push(HoleGoal {
            name: name.to_owned(),
            span,
            expected: expected.clone(),
            bindings: self
                .bindings
                .iter()
                .map(|(name, binding)| (name.clone(), binding.ty.clone()))
                .collect(),
        });
        Ok(expected)
    }

    fn compile_hole(
        &mut self,
        name: &str,
        annotation: Option<&TypeExpr>,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let ty = self.hole_goal(name, annotation, span, expected)?;
        Ok(self.node(
            span,
            ty,
            BTreeSet::new(),
            CoreForm::Hole(name.to_owned()),
            None,
        ))
    }

    fn score_holes(&mut self, statement: &Stmt) -> Result<(), CompileDiagnostic> {
        match statement {
            Stmt::VoiceDecl { body, .. } | Stmt::InlineVoiceDecl { body, .. } => {
                self.pattern_holes(body, Some(&DslType::Pattern))
            }
            Stmt::LetDecl { name, value, .. } => {
                self.pattern_holes(value, None)?;
                if let Some(ty) = self.score_binding_type(value) {
                    self.bindings.insert(
                        name.clone(),
                        Binding {
                            ty,
                            core: None,
                            origin: name.clone(),
                        },
                    );
                } else {
                    self.bindings.remove(name);
                }
                Ok(())
            }
            Stmt::ModuleDecl {
                signature: None,
                body,
                ..
            } => {
                let surrounding = self.bindings.clone();
                let result = body.iter().try_for_each(|stmt| self.score_holes(stmt));
                self.bindings = surrounding;
                result
            }
            _ => Ok(()),
        }
    }

    fn pattern_holes(
        &mut self,
        expr: &Expr,
        expected: Option<&DslType>,
    ) -> Result<(), CompileDiagnostic> {
        match expr {
            Expr::Hole {
                name,
                annotation,
                span,
            } => {
                if !self.holes.iter().any(|goal| {
                    (goal.span.start, goal.span.end) == (span.start, span.end) && goal.name == *name
                }) {
                    self.hole_goal(name, annotation.as_ref(), *span, expected)?;
                }
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                self.pattern_holes(cond, Some(&DslType::Bool))?;
                self.pattern_holes(then, expected)?;
                self.pattern_holes(otherwise, expected)?;
            }
            Expr::Match { scrutinee, cases } => {
                self.pattern_holes(scrutinee, None)?;
                let ty = self.score_binding_type(scrutinee);
                for case in cases {
                    let binding = match (&case.pat, &ty) {
                        (crate::MatchPattern::Identifier { name }, Some(ty)) => {
                            Some((name.as_str(), ty.clone()))
                        }
                        _ => None,
                    };
                    self.with_score_binding(binding, |compiler| {
                        if let Some(guard) = &case.guard {
                            compiler.pattern_holes(guard, Some(&DslType::Bool))?;
                        }
                        compiler.pattern_holes(&case.body, expected)
                    })?;
                }
            }
            Expr::Let { name, value, body } => {
                self.pattern_holes(value, None)?;
                let binding = self.score_binding_type(value).map(|ty| (name.as_str(), ty));
                self.with_score_binding(binding, |compiler| {
                    compiler.pattern_holes(body, expected)
                })?;
            }
            Expr::Call {
                func, args, kwargs, ..
            } if func == "scan" => {
                for (index, argument) in args.iter().enumerate() {
                    self.pattern_holes(argument, (index == 0).then_some(&DslType::Integer))?;
                }
                for argument in kwargs {
                    self.pattern_holes(
                        &argument.value,
                        (argument.key == "count").then_some(&DslType::Integer),
                    )?;
                }
            }
            Expr::Pipe { left, right, .. } => {
                self.pattern_holes(left, expected)?;
                self.pattern_holes(right, None)?;
            }
            Expr::Compose { left, right } | Expr::Stack { left, right } => {
                self.pattern_holes(left, expected)?;
                self.pattern_holes(right, expected)?;
            }
            _ => {
                for child in crate::transform_checks::expr_children(expr) {
                    self.pattern_holes(child, None)?;
                }
            }
        }
        Ok(())
    }

    fn score_binding_type(&self, value: &Expr) -> Option<DslType> {
        match value {
            Expr::MiniString { .. } => Some(DslType::Pattern),
            Expr::StringLit { .. } => Some(DslType::Text),
            Expr::Symbol { .. } => Some(DslType::Symbol),
            Expr::Number {
                is_float: false,
                unit,
                ..
            } if unit.is_empty() => Some(DslType::Integer),
            _ => expression_path(value).and_then(|parts| {
                self.bindings
                    .get(&parts.join("."))
                    .map(|binding| binding.ty.clone())
            }),
        }
    }

    fn with_score_binding(
        &mut self,
        binding: Option<(&str, DslType)>,
        f: impl FnOnce(&mut Self) -> Result<(), CompileDiagnostic>,
    ) -> Result<(), CompileDiagnostic> {
        let Some((name, ty)) = binding else {
            return f(self);
        };
        let previous = self.bindings.insert(
            name.to_owned(),
            Binding {
                ty,
                core: None,
                origin: name.to_owned(),
            },
        );
        let result = f(self);
        self.bindings.remove(name);
        if let Some(binding) = previous {
            self.bindings.insert(name.to_owned(), binding);
        }
        result
    }

    fn compile_record_update(
        &mut self,
        args: &[Expr],
        replacements: &[crate::KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [original] = args else {
            return Err(CompileDiagnostic::new(
                "dsl.record-update",
                span,
                "write update(record, field=value)",
            ));
        };
        if replacements.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.record-update",
                span,
                "update needs at least one replacement field",
            ));
        }
        let record = self.compile_expr(original, span)?;
        let available = record_fields(&record.ty).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.record-update",
                span,
                format!("cannot update a value of type `{}`", record.ty),
            )
        })?;
        let mut fields = BTreeMap::new();
        for replacement in replacements {
            let expected = available.get(&replacement.key).ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.record-field",
                    span,
                    format!("cannot update unknown record field `{}`", replacement.key),
                )
            })?;
            let value = self.compile_expected(&replacement.value, span, Some(expected))?;
            if &value.ty != expected {
                return Err(CompileDiagnostic::new(
                    "dsl.record-update-type",
                    value.span,
                    format!(
                        "field `{}` needs `{expected}`, found `{}`",
                        replacement.key, value.ty
                    ),
                ));
            }
            if fields.insert(replacement.key.clone(), value).is_some() {
                return Err(CompileDiagnostic::new(
                    "dsl.duplicate-field",
                    span,
                    format!("update repeats field `{}`", replacement.key),
                ));
            }
        }
        let ty = record.ty.clone();
        let effects = merged_effects(std::iter::once(&record).chain(fields.values()));
        let form = CoreForm::UpdateRecord {
            record: Box::new(record),
            fields,
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    fn compile_projection(
        &mut self,
        record: CoreExpr,
        field: &str,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if let DslType::Axis(axis) = &record.ty {
            return self.compile_axis_label(axis, field, span);
        }
        let ty = record_fields(&record.ty)
            .and_then(|fields| fields.get(field))
            .cloned()
            .ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.record-field",
                    span,
                    format!("`{}` has no known field `{field}`", record.ty),
                )
            })?;
        let effects = record.effects.clone();
        let form = CoreForm::Project {
            record: Box::new(record),
            field: field.to_owned(),
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    fn compile_integer_op(
        &mut self,
        operator: &str,
        left: CoreExpr,
        right: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let comparison = !matches!(operator, "+" | "-" | "*");
        if comparison
            && (matches!(left.ty, DslType::Index(_)) || matches!(right.ty, DslType::Index(_)))
            && left.ty != right.ty
        {
            return Err(CompileDiagnostic::new(
                "dsl.index-axis",
                span,
                format!("cannot compare `{}` with `{}`", left.ty, right.ty),
            ));
        }
        if !(left.ty == DslType::Integer && right.ty == DslType::Integer
            || comparison && left.ty == right.ty && matches!(left.ty, DslType::Index(_)))
        {
            return Err(CompileDiagnostic::new(
                "dsl.integer-operands",
                span,
                format!(
                    "`{operator}` needs two Integer operands, found `{}` and `{}`",
                    left.ty, right.ty
                ),
            ));
        }
        let effects = merged_effects([&left, &right]);
        let value = integer_result(operator, left.value.as_ref(), right.value.as_ref(), span)?;
        let ty = if comparison {
            DslType::Bool
        } else {
            DslType::Integer
        };
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::IntegerOp {
                operator: operator.to_owned(),
                left: Box::new(left),
                right: Box::new(right),
            },
            value,
        ))
    }

    fn compile_reference(
        &mut self,
        path: &[String],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if let Some(binding) = self.bindings.get(&path.join(".")) {
            if let Some(core) = &binding.core {
                checked_effects::require_handled(core, "value reference")?;
            }
            return Ok(self.node(
                span,
                binding.ty.clone(),
                BTreeSet::new(),
                CoreForm::Reference(binding.origin.clone()),
                binding.core.as_ref().and_then(|core| core.value.clone()),
            ));
        }
        if let Some(split) = (1..path.len())
            .rev()
            .find(|split| self.bindings.contains_key(&path[..*split].join(".")))
        {
            let mut record = self.compile_reference(&path[..split], span)?;
            for label in &path[split..] {
                record = self.compile_projection(record, label, span)?;
            }
            return Ok(record);
        }
        if path.len() > 1 && self.module_namespace(&path[0]) {
            return Err(unavailable_module_member(
                &path[0],
                &path[1..].join("."),
                span,
            ));
        }
        let component = self.resolve_component(path, span)?;
        let (ty, effects) = component_type(&component);
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Component {
                identity: component.identity,
                arguments: Vec::new(),
                parameters: BTreeMap::new(),
            },
            None,
        ))
    }

    fn compile_component(
        &mut self,
        path: &[String],
        arguments: Vec<CoreExpr>,
        parameters: BTreeMap<String, CoreExpr>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let component = self.resolve_component(path, span)?;
        let (declared_type, mut effects) = component_type(&component);
        effects.extend(merged_effects(&arguments));
        effects.extend(merged_effects(parameters.values()));

        let mut parameter_values = BTreeMap::new();
        for (name, value) in &parameters {
            let key = StableKey::new(name.clone()).map_err(|error| {
                CompileDiagnostic::new(
                    "dsl.invalid-parameter-name",
                    value.span,
                    format!("`{name}` cannot be a package parameter key: {error}"),
                )
            })?;
            let package_value = value.value.clone().ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.non-structural-parameter",
                    value.span,
                    format!(
                        "parameter `{name}` of `{}` is not a compile-time structural value",
                        component.identity
                    ),
                )
                .with_applicability(component.contract.applicability.clone())
                .with_remediation(component.contract.remediation.clone())
            })?;
            parameter_values.insert(key, package_value);
        }

        let value = if matches!(
            component.contract.kind,
            ComponentKind::Constructor | ComponentKind::Notation
        ) {
            let input = if arguments.is_empty() {
                PackageValue::Unit
            } else {
                let values = package_values(&arguments).ok_or_else(|| {
                    CompileDiagnostic::new(
                        "dsl.non-structural-input",
                        span,
                        format!(
                            "input to `{}` is not a compile-time structural value",
                            component.identity
                        ),
                    )
                    .with_applicability(component.contract.applicability.clone())
                    .with_remediation(component.contract.remediation.clone())
                })?;
                if values.len() == 1 {
                    values.into_iter().next().expect("one item")
                } else {
                    PackageValue::List(values)
                }
            };
            let request = ComponentRequest::new(input).with_parameters(parameter_values);
            match self.registry.invoke(&component.key, &request) {
                Ok(value) => Some(value),
                Err(error) => {
                    let expanded =
                        format!(
                            "{}({})",
                            component.identity,
                            arguments
                                .iter()
                                .map(CoreExpr::canonical)
                                .chain(parameters.iter().map(|(name, value)| {
                                    format!("{name}={}", value.canonical())
                                }))
                                .collect::<Vec<_>>()
                                .join(",")
                        );
                    return Err(Self::domain_error(
                        "dsl.package-constructor-rejected",
                        span,
                        &component,
                        &error.to_string(),
                    )
                    .with_expanded_core(expanded));
                }
            }
        } else {
            None
        };

        let form = CoreForm::Component {
            identity: component.identity.clone(),
            arguments,
            parameters,
        };
        let core = self.node(span, declared_type, effects, form, value);
        self.maybe_lint_low_level(&component, &core);
        Ok(core)
    }

    fn compile_list(
        &mut self,
        items: Vec<CoreExpr>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let item_type = items
            .first()
            .map_or(DslType::Unknown, |item| item.ty.clone());
        if let Some(conflict) = items
            .iter()
            .find(|item| !types_compatible(&item_type, &item.ty))
        {
            return Err(CompileDiagnostic::new(
                "dsl.heterogeneous-list",
                conflict.span,
                format!(
                    "list item has type `{}`, expected `{item_type}`",
                    conflict.ty
                ),
            )
            .with_remediation("use a tuple for heterogeneous values"));
        }
        let value = package_values(&items).map(PackageValue::List);
        let effects = merged_effects(&items);
        Ok(self.node(
            span,
            DslType::List(Box::new(item_type)),
            effects,
            CoreForm::List(items),
            value,
        ))
    }

    fn compile_record(&mut self, fields: BTreeMap<String, CoreExpr>, span: Span) -> CoreExpr {
        let ty = DslType::Record(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), value.ty.clone()))
                .collect(),
        );
        let effects = merged_effects(fields.values());
        let value = fields
            .iter()
            .map(|(name, value)| Some((StableKey::new(name.clone()).ok()?, value.value.clone()?)))
            .collect::<Option<BTreeMap<_, _>>>()
            .map(PackageValue::Record);
        self.node(span, ty, effects, CoreForm::Record(fields), value)
    }

    fn compile_local_call(
        &mut self,
        function: &str,
        arguments: Vec<CoreExpr>,
        parameters: &BTreeMap<String, CoreExpr>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !parameters.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.local-call-named-arguments",
                span,
                format!("generic local function `{function}` has no declared named parameters"),
            ));
        }
        let binding = self.bindings.get(function).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.unknown-name",
                span,
                format!("`{function}` is neither a local definition nor an imported component"),
            )
            .with_remediation(
                "define the name, expose it explicitly, or qualify it with a package alias",
            )
        })?;
        let (result, row) = call_result(function, &binding.ty, &arguments, span)?;
        let visible = call_visibility(&binding.ty, &row, span)?;
        let origin = binding.origin.clone();
        let mut effects = merged_effects(&arguments);
        effects.extend(row.into_effects());
        if let Some(core) = &binding.core {
            effects.extend(core.effects.iter().cloned());
        }
        let form = CoreForm::Call {
            function: origin,
            arguments,
            visible,
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, result, effects, form, value))
    }

    fn compile_invoke(
        &mut self,
        source: &Expr,
        args: &[Expr],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let callee = self.compile_expr(source, span)?;
        let expected = match &callee.ty {
            DslType::Function { parameters, .. } => parameters.as_slice(),
            _ => &[],
        };
        let arguments = args
            .iter()
            .enumerate()
            .map(|(index, arg)| self.compile_argument(arg, span, expected.get(index)))
            .collect::<Result<Vec<_>, _>>()?;
        self.compile_invocation(callee, arguments, &BTreeMap::new(), span)
    }

    fn compile_argument(
        &mut self,
        source: &Expr,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if matches!(expected, Some(DslType::EffectInstance { .. })) {
            return self.instance_reference(source, span);
        }
        self.compile_expected(source, span, expected)
    }

    fn compile_invocation(
        &mut self,
        callee: CoreExpr,
        arguments: Vec<CoreExpr>,
        named: &BTreeMap<String, CoreExpr>,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !named.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.local-call-named-arguments",
                span,
                "function values take positional arguments",
            ));
        }
        let (result, row) = call_result("function value", &callee.ty, &arguments, span)?;
        let visible = call_visibility(&callee.ty, &row, span)?;
        let mut effects = merged_effects(std::iter::once(&callee).chain(&arguments));
        effects.extend(row.into_effects());
        let form = CoreForm::Invoke {
            callee: Box::new(callee),
            arguments,
            visible,
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, result, effects, form, value))
    }

    fn fold_form(
        &self,
        form: &CoreForm,
        span: Span,
    ) -> Result<Option<PackageValue>, CompileDiagnostic> {
        reduce::package_value(form, &self.definitions, self.providers, span)
    }

    fn apply_transform(
        &mut self,
        value: CoreExpr,
        transform: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let DslType::Transform { source, target } = &transform.ty else {
            return Err(CompileDiagnostic::new(
                "dsl.expected-transform",
                transform.span,
                format!(
                    "right side of `|>` has type `{}`, not a transform",
                    transform.ty
                ),
            )
            .with_expanded_core(transform.canonical())
            .with_remediation(
                "select or construct a package component of kind `typed_transform`",
            ));
        };
        if !types_compatible(source, &value.ty) {
            let diagnostic = CompileDiagnostic::new(
                "dsl.transform-source-mismatch",
                span,
                format!(
                    "transform accepts `{source}` but pipeline supplies `{}`",
                    value.ty
                ),
            )
            .with_expanded_core(transform.canonical());
            return Err(self.guide_core_diagnostic(diagnostic, &transform));
        }
        let ty = (**target).clone();
        let mut effects = value.effects.clone();
        effects.extend(transform.effects.clone());
        // Fully structural deterministic/partial transforms may run at
        // elaboration so later package constructors can consume their typed
        // output. Relational, optimizing, stochastic, interactive, and
        // continuous transforms remain requests for their proper handlers.
        let structural_value = match (&value.value, &transform.form) {
            (
                Some(input),
                CoreForm::Component {
                    identity,
                    arguments,
                    parameters,
                },
            ) if arguments.is_empty()
                && transform.effects.iter().all(|effect| {
                    matches!(
                        effect,
                        EffectClass::Pure | EffectClass::Partial | EffectClass::Capability(_)
                    )
                }) =>
            {
                let parameter_values = parameters
                    .iter()
                    .map(|(name, expression)| {
                        let key = StableKey::new(name.clone()).map_err(|error| {
                            CompileDiagnostic::new(
                                "dsl.invalid-parameter-name",
                                expression.span,
                                format!("`{name}` cannot be a package parameter key: {error}"),
                            )
                        })?;
                        let value = expression.value.clone().ok_or_else(|| {
                            let diagnostic = CompileDiagnostic::new(
                                "dsl.non-structural-parameter",
                                expression.span,
                                format!(
                                    "parameter `{name}` of `{identity}` is not a compile-time structural value"
                                ),
                            );
                            self.guide_identity_diagnostic(diagnostic, identity)
                        })?;
                        Ok((key, value))
                    })
                    .collect::<Result<BTreeMap<_, _>, CompileDiagnostic>>()?;
                let key = StableKey::new(identity.component.clone()).map_err(|error| {
                    CompileDiagnostic::new(
                        "dsl.invalid-component-identity",
                        transform.span,
                        format!("package component identity is invalid: {error}"),
                    )
                })?;
                let request =
                    ComponentRequest::new(input.clone()).with_parameters(parameter_values);
                Some(self.registry.invoke(&key, &request).map_err(|error| {
                    let diagnostic = CompileDiagnostic::new(
                        "dsl.package-transform-rejected",
                        span,
                        format!("typed transform `{identity}` rejected its input: {error}"),
                    )
                    .with_expanded_core(transform.canonical());
                    self.guide_identity_diagnostic(diagnostic, identity)
                })?)
            }
            _ => None,
        };
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Apply {
                value: Box::new(value),
                transform: Box::new(transform),
            },
            structural_value,
        ))
    }

    fn compose(
        &mut self,
        first: CoreExpr,
        second: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let DslType::Transform {
            source: first_source,
            target: first_target,
        } = &first.ty
        else {
            return Err(expected_transform(first.span, "left side of `>>`", &first));
        };
        let DslType::Transform {
            source: second_source,
            target: second_target,
        } = &second.ty
        else {
            return Err(expected_transform(
                second.span,
                "right side of `>>`",
                &second,
            ));
        };
        if !types_compatible(first_target, second_source) {
            return Err(CompileDiagnostic::new(
                "dsl.transform-composition-mismatch",
                span,
                format!(
                    "first transform produces `{first_target}` but second accepts `{second_source}`"
                ),
            )
            .with_expanded_core(format!("{} >> {}", first.canonical(), second.canonical()))
            .with_remediation("insert an explicit package bridge transform between these sorts"));
        }
        let ty = DslType::Transform {
            source: first_source.clone(),
            target: second_target.clone(),
        };
        let mut effects = first.effects.clone();
        effects.extend(second.effects.clone());
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Sequential {
                first: Box::new(first),
                second: Box::new(second),
            },
            None,
        ))
    }

    fn parallel(
        &mut self,
        left: CoreExpr,
        right: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let DslType::Transform {
            source: left_source,
            target: left_target,
        } = &left.ty
        else {
            return Err(expected_transform(left.span, "left side of `||`", &left));
        };
        let DslType::Transform {
            source: right_source,
            target: right_target,
        } = &right.ty
        else {
            return Err(expected_transform(right.span, "right side of `||`", &right));
        };
        let ty = DslType::Transform {
            source: Box::new(DslType::Tuple(vec![
                (**left_source).clone(),
                (**right_source).clone(),
            ])),
            target: Box::new(DslType::Tuple(vec![
                (**left_target).clone(),
                (**right_target).clone(),
            ])),
        };
        let mut effects = left.effects.clone();
        effects.extend(right.effects.clone());
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Parallel {
                left: Box::new(left),
                right: Box::new(right),
            },
            None,
        ))
    }

    fn compile_focus(
        &mut self,
        args: &[Expr],
        kwargs: &[crate::ast::KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let (focus_source, transform_source) = match args {
            [transform] => (
                keyword(kwargs, "name")
                    .or_else(|| keyword(kwargs, "path"))
                    .ok_or_else(|| {
                        CompileDiagnostic::new(
                            "dsl.focus-name-required",
                            span,
                            "`focus` requires `name=:focus_name`",
                        )
                    })?,
                transform,
            ),
            [focus, transform] => (focus, transform),
            _ => {
                return Err(CompileDiagnostic::new(
                    "dsl.focus-arity",
                    span,
                    "`focus` expects `focus(name, transform)` or `focus(transform, name=:name)`",
                ));
            }
        };
        let focus_text = source_scalar(focus_source).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.focus-name-literal",
                focus_source.span().unwrap_or(span),
                "focus name must be a symbol or string literal",
            )
        })?;
        let name = FocusName::new(focus_text.clone()).map_err(|error| {
            CompileDiagnostic::new(
                "dsl.invalid-focus-name",
                focus_source.span().unwrap_or(span),
                format!("invalid focus name `{focus_text}`: {error}"),
            )
        })?;
        let transform = self.compile_expr(transform_source, span)?;
        if !matches!(transform.ty, DslType::Transform { .. }) {
            return Err(expected_transform(
                transform.span,
                "focused expression",
                &transform,
            ));
        }
        let model = if let Some(model) = keyword(kwargs, "model") {
            source_scalar(model).ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.focus-model-literal",
                    model.span().unwrap_or(span),
                    "focus model must be a stable string or symbol",
                )
            })?
        } else {
            first_model(&transform).ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.focus-model-required",
                    span,
                    "the focused transform does not select a unique certified model",
                )
                .with_remediation("pass `model='package.model@revision'` explicitly")
            })?
        };
        StableKey::new(model.clone()).map_err(|error| {
            CompileDiagnostic::new(
                "dsl.invalid-focus-model",
                span,
                format!("focus model `{model}` is not a stable model key: {error}"),
            )
        })?;
        let ty = transform.ty.clone();
        let effects = transform.effects.clone();
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Focus {
                name,
                model,
                transform: Box::new(transform),
            },
            None,
        ))
    }

    fn compile_context(
        &mut self,
        args: &[Expr],
        kwargs: &[crate::ast::KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [value_source] = args else {
            return Err(CompileDiagnostic::new(
                "dsl.context-arity",
                span,
                "`context` expects exactly one positional expression",
            ));
        };
        let value = self.compile_expr(value_source, span)?;
        let theory = keyword(kwargs, "theory")
            .map(|source| {
                source_scalar(source).ok_or_else(|| {
                    CompileDiagnostic::new(
                        "dsl.context-theory-literal",
                        source.span().unwrap_or(span),
                        "theory selection must be a string or symbol",
                    )
                })
            })
            .transpose()?;
        let model = keyword(kwargs, "model")
            .map(|source| {
                source_scalar(source).ok_or_else(|| {
                    CompileDiagnostic::new(
                        "dsl.context-model-literal",
                        source.span().unwrap_or(span),
                        "model selection must be a string or symbol",
                    )
                })
            })
            .transpose()?;
        let (available_theories, available_models) = component_contexts(&value);
        if let Some(theory) = &theory
            && !available_theories.iter().any(|item| item == theory)
        {
            return Err(CompileDiagnostic::new(
                "dsl.context-theory-not-applicable",
                span,
                format!("theory `{theory}` is not provided by the expression's packages"),
            )
            .with_applicability(format!(
                "available theories: {}",
                available_theories.join(", ")
            ))
            .with_remediation("select one of the expanded theory identities"));
        }
        if let Some(model) = &model
            && !available_models.iter().any(|item| item == model)
        {
            return Err(CompileDiagnostic::new(
                "dsl.context-model-not-applicable",
                span,
                format!("model `{model}` is not provided by the expression's packages"),
            )
            .with_applicability(format!("available models: {}", available_models.join(", ")))
            .with_remediation("select one of the expanded model identities"));
        }
        let ty = value.ty.clone();
        let effects = value.effects.clone();
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Context {
                theory,
                model,
                value: Box::new(value),
            },
            None,
        ))
    }

    fn compile_realize(
        &mut self,
        args: &[Expr],
        kwargs: &[crate::ast::KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let value_source = args.first().ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.realize-value-required",
                span,
                "`realize` requires a domain value",
            )
        })?;
        let realizer_source = args
            .get(1)
            .or_else(|| keyword(kwargs, "with"))
            .or_else(|| keyword(kwargs, "realizer"))
            .ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.realizer-required",
                    span,
                    "`realize` requires an explicit package realizer",
                )
                .with_remediation("pass `with=package_alias.realizer(...)`")
            })?;
        let value = self.compile_expr(value_source, span)?;
        let realizer = self.compile_expr(realizer_source, span)?;
        let DslType::Realizer { source, target } = &realizer.ty else {
            let diagnostic = CompileDiagnostic::new(
                "dsl.expected-realizer",
                realizer.span,
                format!("selected realization component has type `{}`", realizer.ty),
            )
            .with_expanded_core(realizer.canonical());
            return Err(self.guide_core_diagnostic(diagnostic, &realizer));
        };
        if !types_compatible(source, &value.ty) {
            let diagnostic = CompileDiagnostic::new(
                "dsl.realizer-source-mismatch",
                span,
                format!(
                    "realizer accepts `{source}` but value has type `{}`",
                    value.ty
                ),
            )
            .with_expanded_core(realizer.canonical());
            return Err(self.guide_core_diagnostic(diagnostic, &realizer));
        }

        let policy = keyword(kwargs, "policy")
            .map(|source| self.compile_expr(source, span))
            .transpose()?
            .map(Box::new);
        if let Some(policy) = &policy {
            let DslType::Policy(policy_source) = &policy.ty else {
                let diagnostic = CompileDiagnostic::new(
                    "dsl.expected-policy",
                    policy.span,
                    format!("realization policy has type `{}`", policy.ty),
                );
                return Err(self.guide_core_diagnostic(diagnostic, policy));
            };
            if !types_compatible(policy_source, &value.ty) {
                let diagnostic = CompileDiagnostic::new(
                    "dsl.policy-source-mismatch",
                    policy.span,
                    format!(
                        "policy applies to `{policy_source}`, not the value type `{}`",
                        value.ty
                    ),
                );
                return Err(self.guide_core_diagnostic(diagnostic, policy));
            }
        }

        let constraints = keyword(kwargs, "constraints")
            .map(|source| self.compile_expr(source, span))
            .transpose()?
            .map_or_else(Vec::new, |core| match core.form {
                CoreForm::List(items) => items,
                _ => vec![core],
            });
        for constraint in &constraints {
            let DslType::Constraint(constraint_source) = &constraint.ty else {
                let diagnostic = CompileDiagnostic::new(
                    "dsl.expected-constraint",
                    constraint.span,
                    format!("realization constraint has type `{}`", constraint.ty),
                );
                return Err(self.guide_core_diagnostic(diagnostic, constraint));
            };
            if !types_compatible(constraint_source, &value.ty) {
                let diagnostic = CompileDiagnostic::new(
                    "dsl.constraint-source-mismatch",
                    constraint.span,
                    format!(
                        "constraint applies to `{constraint_source}`, not `{}`",
                        value.ty
                    ),
                );
                return Err(self.guide_core_diagnostic(diagnostic, constraint));
            }
        }

        let seed = keyword(kwargs, "seed")
            .map(|source| self.compile_expr(source, span))
            .transpose()?
            .map_or(Ok(0_u64), |core| match core.value {
                Some(PackageValue::Integer(seed)) if seed >= 0 => Ok(seed as u64),
                _ => Err(CompileDiagnostic::new(
                    "dsl.seed-integer-required",
                    core.span,
                    "realization seed must be a non-negative integer",
                )),
            })?;
        let ty = DslType::RealizationRequest {
            source: Box::new(value.ty.clone()),
            target: target.clone(),
        };
        let mut effects = value.effects.clone();
        effects.extend(realizer.effects.clone());
        if let Some(policy) = &policy {
            effects.extend(policy.effects.clone());
        }
        effects.extend(merged_effects(&constraints));
        Ok(self.node(
            span,
            ty,
            effects,
            CoreForm::Realize {
                value: Box::new(value),
                realizer: Box::new(realizer),
                policy,
                constraints,
                seed,
            },
            None,
        ))
    }

    fn resolve_component(
        &self,
        path: &[String],
        span: Span,
    ) -> Result<ResolvedComponent, CompileDiagnostic> {
        if path.len() == 1 {
            return self.exposed.get(&path[0]).cloned().ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.unqualified-component",
                    span,
                    format!("component `{}` was not explicitly exposed", path[0]),
                )
                .with_remediation(
                    "qualify it as `package_alias.component` or add it to `exposing [...]`",
                )
            });
        }
        let alias = &path[0];
        let local = path[1..].join(".");
        let package = self.packages.get(alias).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.unknown-package-alias",
                span,
                format!("`{alias}` is not an imported package alias"),
            )
            .with_remediation("add an explicit `use package.id as alias` declaration")
        })?;
        let contract = self
            .registry
            .package(&package.id)
            .expect("imported package remains in immutable snapshot");
        let component = resolve_in_contract(contract, &local).map_err(|candidates| {
            CompileDiagnostic::new(
                "dsl.unknown-package-component",
                span,
                format!(
                    "`{local}` is not an unambiguous component of `{}`",
                    package.id
                ),
            )
            .with_applicability(format!("package vocabulary: {}", candidates.join(", ")))
            .with_remediation("select a listed qualified component")
        })?;
        Ok(resolved_component(contract, component))
    }

    fn domain_error(
        code: &str,
        span: Span,
        component: &ResolvedComponent,
        message: &str,
    ) -> CompileDiagnostic {
        CompileDiagnostic::new(
            code,
            span,
            format!("{} rejected the expression: {message}", component.identity),
        )
        .with_applicability(component.contract.applicability.clone())
        .with_remediation(component.contract.remediation.clone())
    }

    fn guide_core_diagnostic(
        &self,
        diagnostic: CompileDiagnostic,
        core: &CoreExpr,
    ) -> CompileDiagnostic {
        match component_identity(core) {
            Some(identity) => self.guide_identity_diagnostic(diagnostic, identity),
            None => diagnostic,
        }
    }

    fn guide_identity_diagnostic(
        &self,
        diagnostic: CompileDiagnostic,
        identity: &QualifiedComponent,
    ) -> CompileDiagnostic {
        let key = StableKey::new(identity.component.clone())
            .expect("expanded registered component identity remains a stable key");
        let contract = &self
            .registry
            .component(&key)
            .expect("expanded component remains in the immutable registry")
            .contract;
        diagnostic
            .with_applicability(contract.applicability.clone())
            .with_remediation(contract.remediation.clone())
    }

    fn maybe_lint_low_level(&mut self, component: &ResolvedComponent, core: &CoreExpr) {
        if component.contract.kind != ComponentKind::Constructor {
            return;
        }
        let Some(output) = &component.contract.output_sort else {
            return;
        };
        let package = PackageId::new(component.identity.package.clone())
            .expect("registered package id remains valid");
        let contract = self
            .registry
            .package(&package)
            .expect("component owner remains registered");
        let notation = contract.notation.iter().find(|notation| {
            notation.output_sort.as_ref() == Some(output)
                && notation.input_sort.as_ref().is_some_and(|input| {
                    local_name(input.as_str()).contains("text")
                        || local_name(input.as_str()).contains("string")
                })
        });
        if let Some(notation) = notation {
            self.lints.push(CompileLint {
                code: "dsl.prefer-package-notation".to_owned(),
                span: core.span,
                message: format!(
                    "the low-level constructor `{}` has a package-declared notation abstraction",
                    component.identity
                ),
                abstraction: resolved_component(contract, notation).identity,
            });
        }
    }

    fn literal(&mut self, span: Span, ty: DslType, value: PackageValue) -> CoreExpr {
        self.node(
            span,
            ty,
            BTreeSet::new(),
            CoreForm::Literal(value.clone()),
            Some(value),
        )
    }

    fn node(
        &mut self,
        span: Span,
        ty: DslType,
        effects: BTreeSet<EffectClass>,
        form: CoreForm,
        value: Option<PackageValue>,
    ) -> CoreExpr {
        let mut core = CoreExpr {
            id: String::new(),
            span,
            ty,
            effects,
            form,
            value,
        };
        core.id = stable_core_id(&core.canonical());
        self.identities.push(SourceCoreIdentity {
            source: span,
            core_id: core.id.clone(),
        });
        core
    }
}

impl CompileDiagnostic {
    fn new(code: impl Into<String>, primary: Span, message: impl Into<String>) -> Self {
        Self {
            code: code.into().into_boxed_str(),
            primary,
            message: message.into().into_boxed_str(),
            applicability: None,
            remediation: None,
            expanded_core: None,
        }
    }

    fn with_applicability(mut self, applicability: impl Into<String>) -> Self {
        self.applicability = Some(applicability.into().into_boxed_str());
        self
    }

    fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into().into_boxed_str());
        self
    }

    fn with_expanded_core(mut self, expanded_core: impl Into<String>) -> Self {
        self.expanded_core = Some(expanded_core.into().into_boxed_str());
        self
    }
}

impl CoreExpr {
    /// Canonical expansion of this expression.
    #[must_use]
    pub fn canonical(&self) -> String {
        let body = match &self.form {
            CoreForm::Literal(value) => canonical_value(value),
            CoreForm::MidiCcTransitions(table) => {
                format!(
                    "midi_cc_transitions({},{})",
                    table.len(),
                    stable_bytes_id(table)
                )
            }
            CoreForm::PerformanceMacro(table) => {
                let bytes = serde_json::to_vec(table).expect("performance table serializes");
                format!("performance_macro({})", stable_bytes_id(&bytes))
            }
            CoreForm::Hole(name) => format!("?{name}"),
            CoreForm::Project { record, field } => {
                format!("project({}, {field})", record.canonical())
            }
            CoreForm::UpdateRecord { record, fields } => format!(
                "update({}, {})",
                record.canonical(),
                fields
                    .iter()
                    .map(|(key, value)| format!("{key}={}", value.canonical()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::IntegerOp {
                operator,
                left,
                right,
            } => format!(
                "int:{operator}({}, {})",
                left.canonical(),
                right.canonical()
            ),
            CoreForm::Reference(name) => format!("local::{name}"),
            CoreForm::Component {
                identity,
                arguments,
                parameters,
            } => {
                let mut entries = arguments
                    .iter()
                    .map(CoreExpr::canonical)
                    .collect::<Vec<_>>();
                entries.extend(
                    parameters
                        .iter()
                        .map(|(name, value)| format!("{name}={}", value.canonical())),
                );
                let context = format!(
                    " theories=[{}] models=[{}]",
                    identity.theories.join(","),
                    identity.models.join(",")
                );
                format!("{identity}({}){context}", entries.join(","))
            }
            CoreForm::List(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(CoreExpr::canonical)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::Record(fields) => format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(name, value)| format!("{name}={}", value.canonical()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::Apply { value, transform } => {
                format!("apply({}, {})", value.canonical(), transform.canonical())
            }
            CoreForm::Sequential { first, second } => {
                format!("sequential({}, {})", first.canonical(), second.canonical())
            }
            CoreForm::Parallel { left, right } => {
                format!("parallel({}, {})", left.canonical(), right.canonical())
            }
            CoreForm::Focus {
                name,
                model,
                transform,
            } => format!(
                "focus(model={model},name={},transform={})",
                name.as_str(),
                transform.canonical()
            ),
            CoreForm::Context {
                theory,
                model,
                value,
            } => format!(
                "context(theory={},model={},value={})",
                theory.as_deref().unwrap_or("_"),
                model.as_deref().unwrap_or("_"),
                value.canonical()
            ),
            CoreForm::Realize {
                value,
                realizer,
                policy,
                constraints,
                seed,
            } => format!(
                "realize(value={},realizer={},policy={},constraints=[{}],seed={seed})",
                value.canonical(),
                realizer.canonical(),
                policy
                    .as_deref()
                    .map_or_else(|| "_".to_owned(), CoreExpr::canonical),
                constraints
                    .iter()
                    .map(CoreExpr::canonical)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::Function { parameters, body } => format!(
                "fn({})={}",
                parameters
                    .iter()
                    .map(|(name, ty)| format!("{name}:{ty}"))
                    .collect::<Vec<_>>()
                    .join(","),
                body.canonical()
            ),
            CoreForm::Call {
                function,
                arguments,
                visible,
            } => format!(
                "call(local::{function},[{}]){}",
                arguments
                    .iter()
                    .map(CoreExpr::canonical)
                    .collect::<Vec<_>>()
                    .join(","),
                canonical_visibility(visible.as_ref()),
            ),
            CoreForm::Invoke {
                callee,
                arguments,
                visible,
            } => format!(
                "invoke({},[{}]){}",
                callee.canonical(),
                canonical_children(arguments),
                canonical_visibility(visible.as_ref()),
            ),
            CoreForm::Perform {
                instance,
                operation,
                arguments,
            } => {
                format!(
                    "perform({instance}.{operation},[{}])",
                    canonical_children(arguments)
                )
            }
            CoreForm::WithInstance {
                instance,
                interface,
                body,
            } => {
                format!("with_instance({instance},{interface},{})", body.canonical())
            }
            CoreForm::Mask { instance, body } => format!("mask({instance},{})", body.canonical()),
            CoreForm::InstanceRef(identity) => format!("instance_ref({identity})"),
            CoreForm::Handle {
                instance,
                clauses,
                body,
                visible,
            } => format!(
                "handle({instance},[{}],{}){}",
                clauses
                    .iter()
                    .map(|(name, clause)| format!("{name}={}", clause.canonical()))
                    .collect::<Vec<_>>()
                    .join(","),
                body.canonical(),
                canonical_visibility(visible.as_ref()),
            ),
            CoreForm::HandlerValue {
                instance,
                clauses,
                state,
                resumes,
                forward,
            } => format!(
                "handler({instance}{}{},[{}])",
                if state.is_some() || !checked_effects::is_one_shot(resumes) {
                    format!(
                        ",state={},resumes={resumes}",
                        state
                            .as_ref()
                            .map_or_else(|| "_".to_owned(), |initial| initial.canonical())
                    )
                } else {
                    String::new()
                },
                if forward.is_empty() {
                    String::new()
                } else {
                    format!(
                        ",forward=[{}]",
                        forward.iter().cloned().collect::<Vec<_>>().join(",")
                    )
                },
                clauses
                    .iter()
                    .map(|(name, clause)| format!("{name}={}", clause.canonical()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::ComposeHandlers(operands) => {
                format!("compose_handlers([{}])", canonical_children(operands))
            }
            CoreForm::ForeignCall {
                provider,
                handler,
                operation,
                result,
                arguments,
            } => format!(
                "foreign_call({provider},{handler},{operation},{result},[{}])",
                canonical_children(arguments)
            ),
            CoreForm::HandleWith {
                handler,
                body,
                visible,
            } => {
                let suffix = if visible.is_empty() {
                    String::new()
                } else {
                    let layers = visible
                        .iter()
                        .map(|layer| canonical_visibility(layer.as_ref()))
                        .collect::<Vec<_>>()
                        .join(";");
                    format!(" layers [{layers}]")
                };
                format!(
                    "handle_with({},{}){suffix}",
                    handler.canonical(),
                    body.canonical()
                )
            }
            CoreForm::Resume(value) => format!("resume({})", value.canonical()),
            CoreForm::ResumeWith { value, state } => {
                format!("resume({},{})", value.canonical(), state.canonical())
            }
            CoreForm::Bind { pat, value, body } => format!(
                "bind({}, {}, {})",
                crate::unparse::unparse_match_pattern(pat),
                value.canonical(),
                body.canonical()
            ),
            CoreForm::Select { value, cases } => format!(
                "select({}, [{}])",
                value.canonical(),
                cases
                    .iter()
                    .map(|case| {
                        let guard = case
                            .guard
                            .as_ref()
                            .map_or_else(String::new, CoreExpr::canonical);
                        format!(
                            "{} {guard} -> {}",
                            crate::unparse::unparse_match_pattern(&case.pat),
                            case.body.canonical()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            CoreForm::Variant { label, payload } => format!(
                "variant:{label}({})",
                payload
                    .as_deref()
                    .map_or_else(String::new, CoreExpr::canonical)
            ),
            CoreForm::ScorePattern(source) => format!("pattern({source:?})"),
            CoreForm::ScoreTransform { name, arguments } => format!(
                "score-transform:{name}([{}])",
                canonical_children(arguments)
            ),
            CoreForm::Finite {
                operation,
                arguments,
            } => format!("finite:{operation:?}([{}])", canonical_children(arguments)),
        };
        let effects = self
            .effects
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        format!("{body} ![{effects}]")
    }
}

/// Elaborate a parsed program against a validated package registry.
pub fn elaborate(
    program: &Program,
    registry: &RegistrySnapshot,
) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
    Compiler::new(registry).elaborate(program)
}

/// Parse and elaborate source in one control-side operation.
pub fn compile(
    source: &str,
    registry: &RegistrySnapshot,
) -> Result<ExpandedProgram, Vec<CompileDiagnostic>> {
    let program = crate::parse(source).map_err(|error| {
        vec![CompileDiagnostic::new(
            "dsl.parse",
            match &error {
                crate::WalkError::SyntaxError { byte, .. } => Span::new(
                    u32::try_from(*byte).unwrap_or(u32::MAX),
                    u32::try_from(byte.saturating_add(1)).unwrap_or(u32::MAX),
                ),
                _ => Span::default(),
            },
            error.to_string(),
        )]
    })?;
    elaborate(&program, registry)
}

/// Executable `expand`: parse, resolve, check, and emit stable qualified core.
///
/// ```
/// use neume_dsl::expand;
/// use neume_package::{PackageRegistry, RegistryId};
///
/// let registry = PackageRegistry::new(RegistryId::new("example.dsl")?);
/// let snapshot = registry.snapshot();
/// let core = expand("id(x: T) = x\nanswer = id(7)\n", &snapshot)
///     .expect("the generic program is structurally well typed");
/// assert!(core.contains("def answer : Integer"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn expand(source: &str, registry: &RegistrySnapshot) -> Result<String, Vec<CompileDiagnostic>> {
    compile(source, registry).map(|program| program.annotated())
}

fn resolved_component(
    package: &PackageContract,
    contract: &ComponentContract,
) -> ResolvedComponent {
    ResolvedComponent {
        identity: QualifiedComponent {
            package: package.id.as_str().to_owned(),
            version: package.version,
            component: contract.key.as_str().to_owned(),
            theories: package
                .theory_dependencies
                .iter()
                .map(|dependency| format!("{}@{}", dependency.theory, dependency.provider.version))
                .collect(),
            models: package
                .model_dependencies
                .iter()
                .map(|dependency| format!("{}@{}", dependency.model, dependency.provider.version))
                .collect(),
            kind: contract.kind,
            summary: contract.summary.clone(),
        },
        contract: contract.clone(),
        key: contract.key.clone(),
    }
}

fn resolve_in_contract<'a>(
    package: &'a PackageContract,
    requested: &str,
) -> Result<&'a ComponentContract, Vec<String>> {
    let exact = package
        .components()
        .filter(|component| component.key.as_str() == requested)
        .collect::<Vec<_>>();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let local = package
        .components()
        .filter(|component| local_name(component.key.as_str()) == requested)
        .collect::<Vec<_>>();
    if local.len() == 1 {
        return Ok(local[0]);
    }
    Err(package
        .components()
        .map(|component| component.key.as_str().to_owned())
        .collect())
}

fn local_name(key: &str) -> &str {
    key.rsplit(['.', '/', ':']).next().unwrap_or(key)
}

fn sort_type(component: &ResolvedComponent, sort: Option<&StableKey>) -> DslType {
    sort.map_or(DslType::Unknown, |sort| DslType::Domain {
        package: format!(
            "{}@{}",
            component.identity.package, component.identity.version
        ),
        sort: sort.as_str().to_owned(),
    })
}

fn component_type(component: &ResolvedComponent) -> (DslType, BTreeSet<EffectClass>) {
    let input = sort_type(component, component.contract.input_sort.as_ref());
    let output = sort_type(component, component.contract.output_sort.as_ref());
    let ty = match component.contract.kind {
        ComponentKind::Constructor | ComponentKind::Notation => output,
        ComponentKind::TypedTransform => DslType::Transform {
            source: Box::new(input),
            target: Box::new(output),
        },
        ComponentKind::Constraint => DslType::Constraint(Box::new(input)),
        ComponentKind::Policy => DslType::Policy(Box::new(input)),
        ComponentKind::Realizer => DslType::Realizer {
            source: Box::new(input),
            target: Box::new(output),
        },
        ComponentKind::Analysis | ComponentKind::Diagnostic => DslType::Function {
            parameters: vec![input],
            result: Box::new(output),
            row: EffectRow::default(),
        },
    };
    let mut effects = BTreeSet::new();
    if component.contract.kind == ComponentKind::TypedTransform {
        effects.insert(EffectClass::Pure);
    }
    for capability in component
        .contract
        .requires
        .iter()
        .chain(&component.contract.provides)
    {
        let key = capability.as_str();
        let effect = if key.contains("partial") {
            EffectClass::Partial
        } else if key.contains("relation") {
            EffectClass::Relational
        } else if key.contains("optimiz") {
            EffectClass::Optimizing
        } else if key.contains("random") || key.contains("stochastic") {
            EffectClass::Stochastic
        } else if key.contains("interactive") || key.contains("live") {
            EffectClass::Interactive
        } else if key.contains("continuous") {
            EffectClass::Continuous
        } else {
            EffectClass::Capability(key.to_owned())
        };
        effects.insert(effect);
    }
    (ty, effects)
}

fn package_values<'a>(values: impl IntoIterator<Item = &'a CoreExpr>) -> Option<Vec<PackageValue>> {
    values
        .into_iter()
        .map(|value| value.value.clone())
        .collect()
}

fn merged_effects<'a>(values: impl IntoIterator<Item = &'a CoreExpr>) -> BTreeSet<EffectClass> {
    values
        .into_iter()
        .flat_map(|value| value.effects.iter().cloned())
        .collect()
}

pub(crate) fn expr_has_hole(expr: &Expr) -> bool {
    matches!(expr, Expr::Hole { .. })
        || crate::transform_checks::expr_children(expr)
            .into_iter()
            .any(expr_has_hole)
}

pub(crate) fn score_has_hole(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::VoiceDecl { body, .. }
        | Stmt::InlineVoiceDecl { body, .. }
        | Stmt::LetDecl { value: body, .. } => expr_has_hole(body),
        Stmt::ModuleDecl {
            signature: None,
            body,
            ..
        } => body.iter().any(score_has_hole),
        _ => false,
    }
}

fn unavailable_module_member(module: &str, member: &str, span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.module-member",
        span,
        format!("`{member}` is outside module `{module}`'s public signature"),
    )
}

fn keyword<'a>(arguments: &'a [crate::ast::KwArg], name: &str) -> Option<&'a Expr> {
    arguments
        .iter()
        .find(|argument| argument.key == name)
        .map(|argument| &argument.value)
}

fn source_scalar(source: &Expr) -> Option<String> {
    match source {
        Expr::StringLit { value } | Expr::MiniString { source: value } => Some(value.clone()),
        Expr::Symbol { name } | Expr::Identifier { name, .. } => Some(name.clone()),
        Expr::QualifiedIdent { parts, .. } => Some(parts.join(".")),
        _ => None,
    }
}

fn expression_path(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Identifier { name, .. } => Some(vec![name.clone()]),
        Expr::QualifiedIdent { parts, .. } => Some(parts.clone()),
        Expr::FieldAccess { obj, field_name } => {
            let mut path = expression_path(obj)?;
            path.push(field_name.clone());
            Some(path)
        }
        _ => None,
    }
}

fn integer_result(
    operator: &str,
    left: Option<&PackageValue>,
    right: Option<&PackageValue>,
    span: Span,
) -> Result<Option<PackageValue>, CompileDiagnostic> {
    let (Some(PackageValue::Integer(left)), Some(PackageValue::Integer(right))) = (left, right)
    else {
        return Ok(None);
    };
    let comparison = match operator {
        "<" => left < right,
        "<=" => left <= right,
        ">" => left > right,
        ">=" => left >= right,
        "==" => left == right,
        "!=" => left != right,
        _ => return checked_arithmetic(operator, *left, *right, span),
    };
    Ok(Some(PackageValue::Bool(comparison)))
}

fn checked_arithmetic(
    operator: &str,
    left: i64,
    right: i64,
    span: Span,
) -> Result<Option<PackageValue>, CompileDiagnostic> {
    let value = match operator {
        "+" => left.checked_add(right),
        "-" => left.checked_sub(right),
        "*" => left.checked_mul(right),
        _ => None,
    };
    value
        .map(|integer| Some(PackageValue::Integer(integer)))
        .ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.integer-overflow",
                span,
                format!("integer computation `{left} {operator} {right}` overflows"),
            )
        })
}

fn call_result(
    function: &str,
    ty: &DslType,
    arguments: &[CoreExpr],
    span: Span,
) -> Result<(DslType, EffectRow), CompileDiagnostic> {
    let DslType::Function {
        parameters,
        result,
        row,
    } = ty
    else {
        return Err(CompileDiagnostic::new(
            "dsl.not-callable",
            span,
            format!("`{function}` has type `{ty}` and is not callable"),
        ));
    };
    if parameters.len() != arguments.len() {
        return Err(CompileDiagnostic::new(
            "dsl.call-arity",
            span,
            format!(
                "`{function}` expects {} arguments, found {}",
                parameters.len(),
                arguments.len()
            ),
        ));
    }
    let mut substitutions = Substitutions::default();
    for (expected, actual) in parameters.iter().zip(arguments) {
        rows::bind_instance_parameter(expected, &actual.ty, &mut substitutions).map_err(
            |detail| {
                CompileDiagnostic::new(
                    "dsl.effect-instance-interface",
                    actual.span,
                    format!("argument to `{function}` is ill-typed: {detail}"),
                )
            },
        )?;
    }
    let pairs = parameters.iter().zip(arguments);
    // A whole argument can fix the row of a lens parameter. Instantiate
    // polymorphic lens arguments after those concrete types are available.
    let mut ordered = pairs
        .clone()
        .filter(|(expected, _)| !matches!(expected, DslType::Lens { .. }))
        .chain(pairs.filter(|(expected, _)| matches!(expected, DslType::Lens { .. })));
    for (expected, actual) in &mut ordered {
        let contextual_callback;
        let expected = if matches!(
            expected,
            DslType::Function { .. } | DslType::EffectInstance { .. }
        ) {
            contextual_callback = rows::contextual_callback(expected, &substitutions)
                .map_err(|detail| CompileDiagnostic::new("dsl.row-instantiation", span, detail))?;
            &contextual_callback
        } else {
            expected
        };
        unify(expected, &actual.ty, &mut substitutions).map_err(|detail| {
            CompileDiagnostic::new(
                "dsl.call-type-mismatch",
                actual.span,
                format!("argument to `{function}` is ill-typed: {detail}"),
            )
        })?;
    }
    let row_error = |detail| CompileDiagnostic::new("dsl.row-instantiation", span, detail);
    Ok((
        substitute(result, &substitutions).map_err(row_error)?,
        rows::substitute_effects(row, &substitutions).map_err(row_error)?,
    ))
}

fn visible_instances(
    row: &EffectRow,
    span: Span,
) -> Result<Option<BTreeSet<String>>, CompileDiagnostic> {
    if row.tails.is_empty() {
        return Ok(None);
    }
    let instances = row.named_instances().cloned().collect::<BTreeSet<_>>();
    if let Some(instance) = instances.iter().find(|name| row.tail_may_contain(name)) {
        return Err(CompileDiagnostic::new(
            "dsl.effect-tunnel-overlap",
            span,
            format!(
                "call can request `{}` both by name and through an open tail",
                checked_effects::instance_label(instance)
            ),
        )
        .with_remediation("give the callback tail a lacks constraint for that instance"));
    }
    Ok(Some(instances))
}

fn call_visibility(
    callee: &DslType,
    row: &EffectRow,
    span: Span,
) -> Result<Option<BTreeSet<String>>, CompileDiagnostic> {
    if !callee.has_open_call_row() {
        return Ok(None);
    }
    let visible = visible_instances(row, span)?;
    Ok(Some(visible.unwrap_or_else(|| {
        row.named_instances().cloned().collect()
    })))
}

fn canonical_visibility(visible: Option<&BTreeSet<String>>) -> String {
    visible.map_or_else(String::new, |names| {
        format!(
            " tunnel_except [{}]",
            names.iter().cloned().collect::<Vec<_>>().join(",")
        )
    })
}

fn builtin_score_transform(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    NAMES
        .get_or_init(|| {
            neume_pattern_transform::default_registry()
                .names()
                .into_iter()
                .collect()
        })
        .contains(name)
}

fn expected_transform(span: Span, position: &str, core: &CoreExpr) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.expected-transform",
        span,
        format!("{position} has type `{}`, not a transform", core.ty),
    )
    .with_expanded_core(core.canonical())
    .with_remediation("select a package component of kind `typed_transform`")
}

fn canonical_children(items: &[CoreExpr]) -> String {
    items
        .iter()
        .map(CoreExpr::canonical)
        .collect::<Vec<_>>()
        .join(",")
}

fn local_origin(name: &str) -> String {
    format!("$local.{name}")
}

fn canonical_value(value: &PackageValue) -> String {
    match value {
        PackageValue::Unit => "()".to_owned(),
        PackageValue::Bool(value) => value.to_string(),
        PackageValue::Integer(value) => value.to_string(),
        PackageValue::Text(value) => format!("{value:?}"),
        PackageValue::List(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_value)
                .collect::<Vec<_>>()
                .join(",")
        ),
        PackageValue::Record(fields) => format!(
            "{{{}}}",
            fields
                .iter()
                .map(|(name, value)| format!("{name}={}", canonical_value(value)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        PackageValue::Variant { tag, value } => {
            format!("{}({})", tag, canonical_value(value))
        }
    }
}

pub(crate) fn stable_core_id(canonical: &str) -> String {
    stable_bytes_id(canonical.as_bytes())
}

fn stable_bytes_id(bytes: &[u8]) -> String {
    // FNV-1a is intentionally specified here rather than delegated to
    // `DefaultHasher`, whose output is not a stable interoperability contract.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("core:{hash:016x}")
}

fn first_model(core: &CoreExpr) -> Option<String> {
    let (_, models) = component_contexts(core);
    if models.len() == 1 {
        Some(models[0].split('@').next().unwrap_or(&models[0]).to_owned())
    } else {
        None
    }
}

fn component_identity(core: &CoreExpr) -> Option<&QualifiedComponent> {
    match &core.form {
        CoreForm::Component { identity, .. } => Some(identity),
        CoreForm::Focus { transform, .. } => component_identity(transform),
        CoreForm::Context { value, .. } => component_identity(value),
        _ => None,
    }
}

fn component_contexts(core: &CoreExpr) -> (Vec<String>, Vec<String>) {
    let mut theories = BTreeSet::new();
    let mut models = BTreeSet::new();
    collect_contexts(core, &mut theories, &mut models);
    (theories.into_iter().collect(), models.into_iter().collect())
}

fn collect_contexts(
    core: &CoreExpr,
    theories: &mut BTreeSet<String>,
    models: &mut BTreeSet<String>,
) {
    match &core.form {
        CoreForm::Component {
            identity,
            arguments,
            parameters,
        } => {
            theories.extend(identity.theories.iter().cloned());
            models.extend(identity.models.iter().cloned());
            for argument in arguments {
                collect_contexts(argument, theories, models);
            }
            for parameter in parameters.values() {
                collect_contexts(parameter, theories, models);
            }
        }
        CoreForm::List(items) => {
            for item in items {
                collect_contexts(item, theories, models);
            }
        }
        CoreForm::Record(fields) => {
            for value in fields.values() {
                collect_contexts(value, theories, models);
            }
        }
        CoreForm::Apply { value, transform } => {
            collect_contexts(value, theories, models);
            collect_contexts(transform, theories, models);
        }
        CoreForm::Sequential { first, second } => {
            collect_contexts(first, theories, models);
            collect_contexts(second, theories, models);
        }
        CoreForm::Parallel { left, right } | CoreForm::IntegerOp { left, right, .. } => {
            collect_contexts(left, theories, models);
            collect_contexts(right, theories, models);
        }
        CoreForm::Focus { transform, .. } => collect_contexts(transform, theories, models),
        CoreForm::Context { value, .. } | CoreForm::Resume(value) => {
            collect_contexts(value, theories, models);
        }
        CoreForm::Realize {
            value,
            realizer,
            policy,
            constraints,
            ..
        } => {
            collect_contexts(value, theories, models);
            collect_contexts(realizer, theories, models);
            if let Some(policy) = policy {
                collect_contexts(policy, theories, models);
            }
            for constraint in constraints {
                collect_contexts(constraint, theories, models);
            }
        }
        CoreForm::Function { body, .. }
        | CoreForm::WithInstance { body, .. }
        | CoreForm::Mask { body, .. } => {
            collect_contexts(body, theories, models);
        }
        CoreForm::Call { arguments, .. }
        | CoreForm::Perform { arguments, .. }
        | CoreForm::ScoreTransform { arguments, .. }
        | CoreForm::ForeignCall { arguments, .. }
        | CoreForm::ComposeHandlers(arguments)
        | CoreForm::Finite { arguments, .. } => {
            for argument in arguments {
                collect_contexts(argument, theories, models);
            }
        }
        CoreForm::Literal(_)
        | CoreForm::MidiCcTransitions(_)
        | CoreForm::PerformanceMacro(_)
        | CoreForm::Reference(_)
        | CoreForm::InstanceRef(_)
        | CoreForm::Hole(_)
        | CoreForm::ScorePattern(_) => {}
        CoreForm::Invoke {
            callee, arguments, ..
        } => {
            collect_contexts(callee, theories, models);
            for argument in arguments {
                collect_contexts(argument, theories, models);
            }
        }
        CoreForm::Handle { body, clauses, .. } => {
            collect_contexts(body, theories, models);
            for clause in clauses.values() {
                collect_contexts(clause, theories, models);
            }
        }
        CoreForm::HandlerValue { clauses, state, .. } => {
            if let Some(state) = state {
                collect_contexts(state, theories, models);
            }
            for clause in clauses.values() {
                collect_contexts(clause, theories, models);
            }
        }
        CoreForm::ResumeWith { value, state } => {
            collect_contexts(value, theories, models);
            collect_contexts(state, theories, models);
        }
        CoreForm::HandleWith { handler, body, .. } => {
            collect_contexts(handler, theories, models);
            collect_contexts(body, theories, models);
        }
        CoreForm::Bind { value, body, .. } => {
            collect_contexts(value, theories, models);
            collect_contexts(body, theories, models);
        }
        CoreForm::Select { value, cases } => {
            collect_contexts(value, theories, models);
            for case in cases {
                if let Some(guard) = &case.guard {
                    collect_contexts(guard, theories, models);
                }
                collect_contexts(&case.body, theories, models);
            }
        }
        CoreForm::Variant { payload, .. } => {
            if let Some(payload) = payload {
                collect_contexts(payload, theories, models);
            }
        }
        CoreForm::Project { record, .. } => collect_contexts(record, theories, models),
        CoreForm::UpdateRecord { record, fields } => {
            collect_contexts(record, theories, models);
            for field in fields.values() {
                collect_contexts(field, theories, models);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neume_package::{
        ComponentError, ComponentImplementation, ModelDependency, ObjectSort, PackageDefinition,
        PackageDependency, PackageRegistry, RegistryId, TheoryDependency,
    };

    #[derive(Clone)]
    struct TestComponent {
        key: StableKey,
        reject: bool,
    }

    impl ComponentImplementation for TestComponent {
        fn key(&self) -> StableKey {
            self.key.clone()
        }

        fn invoke(&self, request: &ComponentRequest) -> Result<PackageValue, ComponentError> {
            let rejected_degree = request.parameters.get(&StableKey::new("degree").unwrap())
                == Some(&PackageValue::Integer(99));
            if self.reject && rejected_degree {
                return Err(ComponentError::new(
                    StableKey::new("test.rejected").unwrap(),
                    "degree 99 is outside this mode",
                ));
            }
            Ok(PackageValue::Variant {
                tag: StableKey::new("test.value").unwrap(),
                value: Box::new(PackageValue::Record(request.parameters.clone())),
            })
        }
    }

    fn key(value: &str) -> StableKey {
        StableKey::new(value).unwrap()
    }

    #[derive(Clone, Copy)]
    struct FixtureGuidance {
        applicability: &'static str,
        remediation: &'static str,
    }

    const DEFAULT_GUIDANCE: FixtureGuidance = FixtureGuidance {
        applicability: "Fixture chord values.",
        remediation: "Supply a structurally valid fixture chord.",
    };

    fn component(
        package: &str,
        local: &str,
        kind: ComponentKind,
        input: Option<&str>,
        output: Option<&str>,
        guidance: FixtureGuidance,
    ) -> ComponentContract {
        let mut component = ComponentContract::new(
            key(&format!("{package}.{local}")),
            kind,
            format!("{local} test component"),
            guidance.applicability,
            guidance.remediation,
        );
        if let Some(input) = input {
            component = component.with_input_sort(key(&format!("{package}.{input}")));
        }
        if let Some(output) = output {
            component = component.with_output_sort(key(&format!("{package}.{output}")));
        }
        component
    }

    fn install(
        registry: &mut PackageRegistry,
        id: &str,
        reject_constructor: bool,
        guidance: FixtureGuidance,
    ) -> RegistrySnapshot {
        let mut contract = PackageContract::new(
            PackageId::new(id).unwrap(),
            PackageVersion::new(2, 3, 4),
            format!("{id} test vocabulary"),
        );
        for sort in ["text", "chord", "event"] {
            contract.vocabulary.object_sorts.push(ObjectSort {
                key: key(&format!("{id}.{sort}")),
                description: format!("{sort} values"),
            });
        }
        contract.constructors.push(component(
            id,
            "chord",
            ComponentKind::Constructor,
            None,
            Some("chord"),
            guidance,
        ));
        contract.notation.push(component(
            id,
            "parse",
            ComponentKind::Notation,
            Some("text"),
            Some("chord"),
            guidance,
        ));
        contract.typed_transforms.push(
            component(
                id,
                "invert",
                ComponentKind::TypedTransform,
                Some("chord"),
                Some("chord"),
                guidance,
            )
            .providing(vec![key("effect.stochastic")]),
        );
        contract.typed_transforms.push(component(
            id,
            "emit",
            ComponentKind::TypedTransform,
            Some("event"),
            Some("event"),
            guidance,
        ));
        contract.constraints.push(component(
            id,
            "in_register",
            ComponentKind::Constraint,
            Some("chord"),
            None,
            guidance,
        ));
        contract.constraints.push(component(
            id,
            "event_only",
            ComponentKind::Constraint,
            Some("event"),
            None,
            guidance,
        ));
        contract.policies.push(component(
            id,
            "pick",
            ComponentKind::Policy,
            Some("chord"),
            None,
            guidance,
        ));
        contract.realizers.push(component(
            id,
            "render",
            ComponentKind::Realizer,
            Some("chord"),
            Some("event"),
            guidance,
        ));
        contract.diagnostics.push(component(
            id,
            "explain",
            ComponentKind::Diagnostic,
            Some("chord"),
            None,
            guidance,
        ));
        let components = contract
            .components()
            .map(|component| TestComponent {
                key: component.key.clone(),
                reject: reject_constructor && component.kind == ComponentKind::Constructor,
            })
            .collect::<Vec<_>>();
        let mut definition = PackageDefinition::new(contract);
        for component in components {
            definition = definition.with_component(component);
        }
        registry.register(definition).unwrap()
    }

    fn registry() -> RegistrySnapshot {
        let mut registry = PackageRegistry::new(RegistryId::new("test.dsl.registry").unwrap());
        install(&mut registry, "org.test.tonal", false, DEFAULT_GUIDANCE)
    }

    #[test]
    fn component_identity_expands_theory_and_model_dependencies() {
        let provider = PackageDependency {
            package: PackageId::new("org.test.model").unwrap(),
            version: PackageVersion::new(5, 1, 0),
        };
        let mut contract = PackageContract::new(
            PackageId::new("org.test.consumer").unwrap(),
            PackageVersion::new(1, 2, 0),
            "consumer",
        );
        contract.theory_dependencies.push(TheoryDependency {
            theory: key("theory.pitch"),
            provider: provider.clone(),
        });
        contract.model_dependencies.push(ModelDependency {
            theory: key("theory.pitch"),
            model: key("model.pitch.edo"),
            provider,
            required_capabilities: vec![key("capability.transpose")],
        });
        let component = ComponentContract::new(
            key("org.test.consumer.transpose"),
            ComponentKind::TypedTransform,
            "transpose",
            "consumer pitch values",
            "supply a consumer pitch value",
        );
        let identity = resolved_component(&contract, &component).identity;
        assert_eq!(identity.theories, ["theory.pitch@5.1.0"]);
        assert_eq!(identity.models, ["model.pitch.edo@5.1.0"]);
    }

    #[test]
    fn expansion_qualifies_package_version_component_and_effects() {
        let registry = registry();
        let source = "\
use org.test.tonal as tonal exposing [chord]
one = chord(root=:c)
changes = [one, tonal.chord(root=:d)]
motion = tonal.invert()
request = realize(one, with=tonal.render(), policy=tonal.pick(), constraints=[tonal.in_register()], seed=7)
";
        let expanded = compile(source, &registry).unwrap();
        let text = expanded.canonical();
        assert!(text.contains("use org.test.tonal@2.3.4 as tonal"));
        assert!(text.contains("org.test.tonal@2.3.4::org.test.tonal.chord"));
        assert!(text.contains("org.test.tonal@2.3.4::org.test.tonal.render"));
        assert!(text.contains("![pure,stochastic]"));
        assert_eq!(
            expanded.definitions[3].1.ty,
            DslType::RealizationRequest {
                source: Box::new(DslType::Domain {
                    package: "org.test.tonal@2.3.4".to_owned(),
                    sort: "org.test.tonal.chord".to_owned(),
                }),
                target: Box::new(DslType::Domain {
                    package: "org.test.tonal@2.3.4".to_owned(),
                    sort: "org.test.tonal.event".to_owned(),
                }),
            }
        );
        assert!(!expanded.identities.is_empty());
        assert!(!expanded.lints.is_empty());
    }

    #[test]
    fn package_ergonomic_expansions_match_stable_snapshots() {
        let registry = registry();
        let cases = [
            (
                "constructor",
                "use org.test.tonal as tonal exposing [chord]\n\
                 home = chord(root=:c)\n",
                include_str!("snapshots/package_constructor.expanded"),
            ),
            (
                "transform",
                "use org.test.tonal as tonal\n\
                 home = tonal.chord(root=:c)\n\
                 motion = tonal.invert() >> focus(:voices, tonal.invert(), model='test.model')\n\
                 moved = home |> motion\n",
                include_str!("snapshots/package_transform.expanded"),
            ),
            (
                "realization",
                "use org.test.tonal as tonal\n\
                 home = tonal.chord(root=:c)\n\
                 request = realize(home, with=tonal.render(), policy=tonal.pick(), constraints=[tonal.in_register()], seed=7)\n",
                include_str!("snapshots/package_realization.expanded"),
            ),
        ];

        for (name, source, expected) in cases {
            let actual = expand(source, &registry).unwrap();
            assert_eq!(actual, expected.trim_end(), "{name} expansion changed");
        }
    }

    #[test]
    fn two_same_named_components_coexist_when_qualified() {
        let mut registry = PackageRegistry::new(RegistryId::new("test.dsl.registry").unwrap());
        install(&mut registry, "org.test.alpha", false, DEFAULT_GUIDANCE);
        let registry = install(&mut registry, "org.test.beta", false, DEFAULT_GUIDANCE);
        let source = "\
use org.test.alpha as alpha
use org.test.beta as beta
a = alpha.invert()
b = beta.invert()
";
        let text = expand(source, &registry).unwrap();
        assert!(text.contains("org.test.alpha@2.3.4::org.test.alpha.invert"));
        assert!(text.contains("org.test.beta@2.3.4::org.test.beta.invert"));
    }

    #[test]
    fn exposed_collision_is_a_compile_error_with_remediation() {
        let mut registry = PackageRegistry::new(RegistryId::new("test.dsl.registry").unwrap());
        install(&mut registry, "org.test.alpha", false, DEFAULT_GUIDANCE);
        let registry = install(&mut registry, "org.test.beta", false, DEFAULT_GUIDANCE);
        let errors = compile(
            "use org.test.alpha exposing [invert]\nuse org.test.beta exposing [invert]\n",
            &registry,
        )
        .unwrap_err();
        assert_eq!(errors[0].code.as_ref(), "dsl.exposed-name-collision");
        assert!(errors[0].remediation.is_some());
    }

    #[test]
    fn ill_typed_transform_composition_fails_before_scheduling() {
        let registry = registry();
        let errors = compile(
            "use org.test.tonal as tonal\nbad = tonal.invert() >> tonal.emit()\n",
            &registry,
        )
        .unwrap_err();
        assert_eq!(
            errors[0].code.as_ref(),
            "dsl.transform-composition-mismatch"
        );
        assert!(errors[0].expanded_core.is_some());
    }

    #[test]
    fn generic_functions_are_capability_neutral_and_polymorphic() {
        let registry = registry();
        let expanded = compile("id(x: T) = x\nanswer = id(7)\n", &registry).unwrap();
        assert_eq!(expanded.definitions[1].1.ty, DslType::Integer);
    }

    #[test]
    fn focus_uses_validated_transform_focus_names() {
        let registry = registry();
        let expanded = compile(
            "use org.test.tonal as tonal\nfocused = focus(:voices, tonal.invert(), model='test.model')\n",
            &registry,
        )
        .unwrap();
        assert!(
            expanded
                .canonical()
                .contains("focus(model=test.model,name=voices,transform=org.test.tonal@2.3.4")
        );
    }

    #[test]
    fn packages_author_domain_diagnostics_without_scheduler_name_checks() {
        let fixtures = [
            (
                "org.test.tonal",
                FixtureGuidance {
                    applicability: "Spelling-aware tonal sonorities in the selected harmonic vocabulary.",
                    remediation: "Choose a chord degree admitted by the tonal vocabulary and preserve its spelling.",
                },
            ),
            (
                "org.test.modal",
                FixtureGuidance {
                    applicability: "Directional modal degrees admitted by the selected ascending or descending carrier.",
                    remediation: "Choose a degree on the active directional carrier or change the declared direction.",
                },
            ),
            (
                "org.test.cyclic",
                FixtureGuidance {
                    applicability: "Pointed-cycle phases owned by the declared complementary role partition.",
                    remediation: "Assign every phase exactly once and preserve the cycle's marked anchor.",
                },
            ),
        ];

        for (package, guidance) in fixtures {
            let mut registry =
                PackageRegistry::new(RegistryId::new(format!("test.dsl.{package}")).unwrap());
            let registry = install(&mut registry, package, true, guidance);
            let source = format!("use {package} as domain\nbad = domain.chord(degree=99)\n");
            let errors = compile(&source, &registry).unwrap_err();
            assert_eq!(errors[0].code.as_ref(), "dsl.package-constructor-rejected");
            assert!(errors[0].message.contains("degree 99 is outside this mode"));
            assert_eq!(
                errors[0].applicability.as_deref(),
                Some(guidance.applicability)
            );
            assert_eq!(errors[0].remediation.as_deref(), Some(guidance.remediation));
            assert!(
                errors[0]
                    .expanded_core
                    .as_deref()
                    .is_some_and(|core| core.contains(&format!("{package}@2.3.4")))
            );

            let source =
                format!("use {package} as domain\nbad = realize(7, with=domain.render())\n");
            let errors = compile(&source, &registry).unwrap_err();
            assert_eq!(errors[0].code.as_ref(), "dsl.realizer-source-mismatch");
            assert_eq!(
                errors[0].applicability.as_deref(),
                Some(guidance.applicability)
            );
            assert_eq!(errors[0].remediation.as_deref(), Some(guidance.remediation));

            let source = format!(
                "use {package} as domain\n\
                 home = domain.chord(root=:c)\n\
                 bad = realize(home, with=domain.render(), constraints=[domain.event_only()])\n"
            );
            let errors = compile(&source, &registry).unwrap_err();
            assert_eq!(errors[0].code.as_ref(), "dsl.constraint-source-mismatch");
            assert_eq!(
                errors[0].applicability.as_deref(),
                Some(guidance.applicability)
            );
            assert_eq!(errors[0].remediation.as_deref(), Some(guidance.remediation));
        }
    }

    #[test]
    fn format_and_expand_are_stable_across_round_trip() {
        let registry = registry();
        let source = "\
use org.test.tonal as tonal exposing [chord]
changes= [chord(root=:c),tonal.chord(root=:d)]
";
        let program = crate::parse(source).unwrap();
        let formatted = crate::unparse(&program);
        let formatted_twice = crate::unparse(&crate::parse(&formatted).unwrap());
        assert_eq!(formatted, formatted_twice);
        let first = compile(source, &registry).unwrap();
        let second = compile(&formatted, &registry).unwrap();
        assert_eq!(
            first.canonical(),
            second.canonical(),
            "semantic canonical form must ignore presentation coordinates"
        );
        assert_ne!(
            first.annotated(),
            second.annotated(),
            "annotated expansion must retain the current source coordinates"
        );
        assert_eq!(
            first
                .definitions
                .iter()
                .map(|(name, expression)| (name, expression.canonical()))
                .collect::<Vec<_>>(),
            second
                .definitions
                .iter()
                .map(|(name, expression)| (name, expression.canonical()))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            first
                .identities
                .iter()
                .map(|identity| &identity.core_id)
                .collect::<Vec<_>>(),
            second
                .identities
                .iter()
                .map(|identity| &identity.core_id)
                .collect::<Vec<_>>()
        );
    }
}
