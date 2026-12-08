//! neume DSL: abstract syntax, tree-sitter walker, and unparser.
//!
//! This crate is the compile-time face of the language: take a `.neu`
//! source string, parse it via `neume_grammar::LANGUAGE`, walk the
//! resulting tree-sitter tree into a typed [`ast::Program`], and
//! optionally unparse a program back to canonical source.
//!
//! Every recursive form lives in the [`ast::Expr`] or [`ast::Stmt`]
//! enum, tagged through serde's `#[serde(tag = ...)]` so JSON
//! round-trips carry the discriminator tag inline.

#![doc(html_root_url = "https://docs.rs/neume-dsl/0.3.0")]

pub mod ast;
pub mod bridge;
pub mod bus_projection;
pub mod constraint_check;
pub mod denote;
pub mod desugar;
pub mod diagnostic;
pub mod elaborate;
pub mod elaborated_program;
pub mod eval;
pub mod eval_session;
pub mod handlers;
pub mod kernel;
pub mod lifecycle;
pub mod macros;
#[cfg(all(feature = "migration", not(target_family = "wasm")))]
pub mod migration;
pub mod mini;
pub mod module_merge;
pub mod objective_solve;
pub mod resolver;
pub mod runtime_providers;
pub mod schedule;
pub mod schedule_boundary;
pub mod syntax_completion;
pub mod theory;
pub mod theory_check;
pub mod to_panproto;
pub mod transform_checks;
pub mod unparse;
pub mod voice_spans;
pub mod walk;

pub use crate::ast::{
    AttrEntry, AttrValue, BarRange, BindingModifier, BusBody, BusTarget, DoStmt, EffectChain,
    EventKind, Expr, HandlerClause, ImprovState, KwArg, MacroBody, MacroControl, MacroParam,
    MacroRange, MappingRule, MatchCase, MatchPattern, ModSource, PackageUse, Program,
    RoleVoiceBinding, SceneAction, SectionTheoryOverride, SectionUnit, SensorIndex, SensorPat,
    Span, Stmt, SurfaceClause, TransformBody, TransformRule, TypeExpr, ValueParam, ZoomSelector,
};
pub use crate::desugar::desugar_program;
pub use crate::elaborate::{
    CompileDiagnostic, CompileLint, Compiler, CoreExpr, CoreForm, DslType, EffectClass,
    EffectLawReport, EffectRow, ExpandedProgram, HoleGoal, LensLawReport, MAX_PERFORMANCE_GESTURES,
    MAX_PERFORMANCE_LANES, PerformanceMacroTable, QualifiedComponent, SourceCoreIdentity, compile,
    elaborate, expand,
};
pub use crate::elaborated_program::{
    ElaboratedProgramCodec, ElaboratedProgramCodecError, elaborated_program_schema,
};
pub use crate::eval_session::{EvalMusic, EvalOutcome, EvalSession, SessionError, render_value};
pub use crate::mini::{
    MiniError, MiniNode, MiniOptions, drum_pitch, mini_to_timetree, mini_to_timetree_with_options,
    parse_mini, parse_mini_ast, resolve_token,
};
pub use crate::runtime_providers::{
    ForeignOperationSignature, RuntimeProviderError, RuntimeProviders,
};
pub use crate::schedule::{
    AutomationPlan, CueBody, DEFAULT_BPM, DEFAULT_PPQ, LiveSolverBuildError, LiveSolverDescriptor,
    ModulationPlan, RenderTrace, Schedule, ScheduleError, SchemaColimitTrace, SectionPlan,
    SolverCueCommand, TempoPoint, TempoRamp, TracedSchedule, TransformApplicationTrace,
    meter_bar_ticks, schedule, schedule_meter, schedule_traced, schedule_traced_with_realization,
    schedule_traced_with_realization_and_registry, schedule_traced_with_registry,
    schedule_traced_with_runtime_providers, schedule_with_realization,
    schedule_with_realization_and_registry, schedule_with_registry,
    schedule_with_runtime_providers,
};
pub use crate::schedule_boundary::{
    MaterializationSequenceError, NamedMaterialization, NamedMaterializationSegment,
    ScheduledMaterialization, ScheduledMaterializationSegment, StructuralRealizationBoundary,
};
pub use crate::unparse::unparse;
pub use crate::walk::{WalkError, errors, parse, walk};
pub use neume_bus::PortKind;
pub use neume_package::PackageValue;
