//! Per-axis feature structs for the neume universal-prototype theory
//! (UPT) factorisation.
//!
//! Each axis (`pitch`, `rhythm`, `groove`, `motif`, `form`,
//! `control`, `space`, `timbre`, `interaction`) ships a `*Features`
//! struct whose fields are orthogonal feature dimensions. Genres
//! inhabit the joint feature space by selecting points along each
//! axis; tradition modules are macro genres that pin a coherent
//! subset of axes plus add named vocabulary.
//!
//! This crate ships only the *features* layer: the data shells are
//! complete and serde-derived. The companion `panproto::Theory`
//! definitions for each axis live in their own crate when the
//! panproto-gat wiring lands; they are an interpretation step over
//! the same feature data.

#![doc(html_root_url = "https://docs.rs/neume-features/0.2.0")]

pub mod control;
pub mod core;
pub mod form;
pub mod groove;
pub mod interaction;
pub mod motif;
pub mod pitch;
pub mod rhythm;
pub mod space;
pub mod timbre;

pub use crate::control::{ControlFeatures, Determinism, ShapeKind, Smoothness};
pub use crate::core::{
    Action, Algebra, AlgebraKind, Cardinality, CardinalityKind, Metric, MetricKind, Order,
    OrderKind, QuotientKind,
};
pub use crate::form::{FormDiscipline, FormFeatures};
pub use crate::groove::{DeviationKind, GrooveDeterminism, GrooveFeatures};
pub use crate::interaction::{
    Coincidence, InteractionFeatures, PeriodRelation, PitchAlignment, RoleAsymmetry,
};
pub use crate::motif::{ContentDomain, MotifFeatures};
pub use crate::pitch::{IntervalGroupKind, PitchFeatures};
pub use crate::rhythm::{AccentDiscipline, GroupingDiscipline, RhythmFeatures};
pub use crate::space::{SpaceFeatures, SpatialDimensionality, SpatialEncoding};
pub use crate::timbre::{SpectralStructure, SynthesisMethod, TimbreFeatures};

/// Free-form parameter map carried by every Features struct's
/// `parameters` field. Carries free-form JSON-shaped scalars at sites the typed fields leave free.
pub type Parameters = std::collections::BTreeMap<String, serde_json::Value>;
