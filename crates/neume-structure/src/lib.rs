//! Theory-indexed structural music carriers.
//!
//! This foundational slice defines stable typed identities. Later structural
//! slices add contexts, diagrams, regions, analyses, correspondences, and
//! derivation carriers without changing the identity contract established
//! here.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod analysis;
mod context;
mod diagram;
mod finite;
mod graph_view;
mod ids;
mod inspection_projection;
mod reference;
mod region;
mod tuning;

pub use analysis::{
    Analysis, AnalysisAuthority, AnalysisDerivationEdge, AnalysisError, AnalysisKind,
    AnalysisMethod, AnalysisOverlay, AnalysisProvenance, AnalysisRealizationRequest, AnalysisSpec,
    AnalysisStatus, Confidence, ProvenanceSource, RealizationKind, SourceReference,
};
pub use context::{
    CapabilityCoordinate, CapabilityName, CapabilityRange, ContextError, ContextField,
    CycleContext, DeterministicSeedPath, EnsembleCapabilities, FieldRequirement,
    InstrumentCapabilities, InstrumentDemand, LiveHorizon, MeterContext, ModelContextRequirements,
    ModelRef, MusicalContext, MusicalContextBuilder, OutputCapability, SeedPathSegment,
    TemporalContext, TemporalMode, TuningControl,
};
pub use diagram::{
    DiagramCarrier, DiagramError, DiagramScope, Entity, EntityKey, EntityKind, ExtensionField,
    ExtensionKey, ExtensionPayload, ExtensionText, ExtensionValue, MusicalDiagram,
    MusicalDiagramBuilder, Relation, RelationEndpoint, RelationKey, RelationKind, ScopeField,
    ScopeIdentity,
};
pub use finite::{FiniteAxis, FiniteError, IndexMap, MAX_AXIS_POINTS};
pub use graph_view::{
    GraphAdjacencySummary, GraphNodeProjection, GraphProjectionFidelity, GraphRelationProjection,
    GraphViewComplement, GraphViewDocument, GraphViewError, StructuralGraphProjection,
};
pub use ids::{
    AnalysisId, ContextId, CorrespondenceId, DerivationNodeId, DiagramId, EntityId, ModelId,
    RealizationId, RegionId, RelationId, TheoryId, TransformStepId, TypedIdParseError,
};
pub use inspection_projection::{AnalysisInspectionProjection, project_analyses};
pub use reference::{AnalysisFrameRef, PackageRef, ReferenceError, TheoryRef};
pub use region::{
    CyclicSupport, DisjointSupport, FiniteInterval, HierarchyNode, MusicalRegion, RegionError,
    RegionSupport, SupportKind,
};
pub use tuning::{
    EqualDivisionTuning, Frequency, FrequencyReference, FrequencyTuning, NamedTuningRef,
    RatioTuning, TuningError, TuningRatio, TuningReference,
};
