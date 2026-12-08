//! Typed, one-way `Pattern -> Pattern` transformations.
//!
//! Each public function in this crate is a transformation of a
//! [`neume_core::Pattern`] that returns a new pattern with the
//! receiver unchanged. The full set: humanize, swing, strip, fade, ghost,
//! chromatic approach, accent, grace notes, phrase contour, groove
//! template, push/pull beats, vinyl drift, and the velocity-curve
//! dynamic-shape helpers.
//!
//! These operations are not bidirectional transforms: they do not promise
//! `GetPut`, `PutGet`, or `PutPut`.
//! Lawful structural optics live in [`neume_transform::StructuralOptic`] and
//! are registered through [`neume_transform::FocusRegistry`].

#![doc(html_root_url = "https://docs.rs/neume-pattern-transform/0.2.0")]

pub mod accent;
pub mod approach;
pub mod choice;
pub mod color;
pub mod common;
pub mod density;
pub mod dynamic;
pub mod euclid;
pub mod fade;
pub mod figuration;
pub mod ghost;
pub mod glide;
pub mod grace;
pub mod groove;
pub mod humanize;
pub mod interlock;
pub mod laya;
pub mod noise;
pub mod note_walk;
pub mod ornament;
pub mod phrase;
pub mod process;
pub mod punctuate;
pub mod quantize;
pub mod random_walk;
pub mod series;
pub mod strip;
pub mod structural_transition;
pub mod swing;
pub mod timing;
pub mod typed;

pub mod instances;
pub mod registry;

pub use crate::instances::default_registry;
pub use crate::registry::{
    PatternTransform, PatternTransformArg, PatternTransformArgKey, PatternTransformContext,
    PatternTransformError, PatternTransformRegistry, expect_f64, expect_i32, expect_u32, opt_u64,
};

pub use crate::accent::apply_accent_pattern;
pub use crate::approach::chromatic_approach;
pub use crate::choice::{WeightedVariant, choose};
pub use crate::color::color;
pub use crate::common::{PatternTransformTarget, clamp_velocity};
pub use crate::density::density;
pub use crate::dynamic::{DynamicShape, velocity_at_position};
pub use crate::euclid::{Euclid, Onsets, bjorklund, realize_onsets};
pub use crate::fade::{fade_in, fade_out, velocity_arc};
pub use crate::figuration::{
    FigurationCell, FigurationStep, Flags, Selector, VelMap,
    VelocityTier as FigurationVelocityTier, realize_cell,
};
pub use crate::ghost::ghost;
pub use crate::glide::glide;
pub use crate::grace::{GraceDirection, add_grace_notes};
pub use crate::groove::{GrooveTemplate, apply_groove, apply_groove_template};
pub use crate::humanize::humanize;
pub use crate::interlock::{
    ChromaticNeighbor, ModalNeighborResolver, Role, RoleRule, RoleScheme, RoleSpec, derive_roles,
    derive_roles_with_neighbor,
};
pub use crate::laya::{Laya, LevelMode, density_level};
pub use crate::noise::uniform_noise;
pub use crate::note_walk::note_walk;
pub use crate::ornament::{Ornament, OrnamentedPattern, realize_ornament_pattern};
pub use crate::phrase::{PhraseContour, apply_phrase_contour};
pub use crate::process::{
    CycleArgs, CycleObservation, Process, ProcessError, ProcessTrace, StepFn, SymbolMap, observe,
    unfold,
};
pub use crate::punctuate::{
    Punctuate, StrokeBinding, StrokeHit, realize_punctuation, rotate_strokes,
};
pub use crate::quantize::{
    ModalDirection, ModalFrameView, ModeWalk, Quantize, mode_walk, quantize, traverse_pitch,
};
pub use crate::random_walk::{RandomWalkPoint, random_walk};
pub use crate::series::{Row, SeriesTransform, realize_degree_series};
pub use crate::strip::strip;
pub use crate::structural_transition::{
    DensityStage, LeadershipCue, LeadershipCueKind, LeadershipTransition, PunctuationBehavior,
    PunctuationTransition, RoleDisposition, RoleTransition, RoleTransitionEvidence,
    StructuralTransition, StructuralTransitionError, StructuralTransitionEvidence, TempoFlow,
    TransitionMarker, TransitionProvenance, TransitionRatio, apply_structural_transition,
};
pub use crate::swing::swing;
pub use crate::timing::{apply_vinyl_drift, apply_vinyl_drift_periodic, push_pull_beats};
pub use crate::typed::{PatternTransformValue, typed_generic_pattern_registry};
pub use neume_ornament::OrnamentRegistry;
