//! Algebraic spine of the neume composition system.
//!
//! This crate defines the immutable data types that every other neume
//! crate consumes: the [`Event`] trait and its [`MidiEvent`] realisation,
//! plus [`Pattern`], [`Voice`], [`Section`], [`Composition`], and [`Album`],
//! each generic over an event type, plus the timing constants and
//! meter helpers that anchor everything in absolute ticks.
//!
//! The crate is pure data and pure functions. It does no I/O, no parsing,
//! no scheduling. Every transformation method returns a new value; the
//! receiver is never mutated. `serde` derives are present on every public
//! type so panproto schema construction is a direct call, with no manual
//! conversion step.

#![doc(html_root_url = "https://docs.rs/neume-core/0.3.0")]

pub mod album;
pub mod annotated_event;
pub mod articulation;
pub mod composition;
pub mod context;
pub mod cycle;
pub mod dynamics;
pub mod ease;
pub mod event;
pub mod identity;
pub mod migrations;
pub mod pattern;
pub mod pitch_bend;
pub mod pitch_gesture;
pub mod query;
pub mod sample_bank;
pub mod schema;
pub mod section;
pub mod section_metadata;
pub mod signal;
pub mod source_span;
pub mod ticks;
pub mod time_pattern;
pub mod timeline;
pub mod voice;
pub mod warp;

pub use crate::album::Album;
pub use crate::annotated_event::AnnotatedMidiEvent;
pub use crate::articulation::{
    Articulation, EventDecoration, NotationHint, OrnamentGesture, OrnamentRef, Side,
    articulation_duration_factor, articulation_velocity_bump, decoration_duration_factor,
    decoration_velocity_bump,
};
pub use crate::composition::Composition;
pub use crate::context::{HarmonicContext, RhythmicContext};
pub use crate::cycle::{CycleError, CycleForm, CycleFormWire, CyclePhase, MeterSpec, StrokeClass};
pub use crate::dynamics::{Direction, Dynamic, DynamicMark, DynamicTimeline};
pub use crate::ease::{Ease, seconds_eased_ramp, seconds_linear_ramp};
pub use crate::event::{DegreeEvent, Event, MidiEvent};
pub use crate::identity::{CanonicalBytes, IdentityDomain, ParseSemanticIdError, SemanticId};
pub use crate::migrations::{
    album_to_composition_migration, annotated_to_midi_migration, composition_to_album_migration,
    composition_to_section_migration, midi_to_annotated_migration, pattern_to_voice_migration,
    section_to_composition_migration, voice_to_pattern_migration,
};
pub use crate::pattern::Pattern;
pub use crate::pitch_bend::PitchBendEvent;
pub use crate::pitch_gesture::{
    MidiPitchScope, PitchBendRange, PitchCurveInterpolation, PitchGesture,
    PitchGestureApproximation, PitchGestureCurve, PitchGestureError, PitchGestureEvidence,
    PitchGesturePoint, PitchGestureRealization, PitchGestureTarget, PitchGestureTargetKind,
    PitchRangeOverflow,
};
pub use crate::query::{QueryPattern, SpanQuery};
pub use crate::sample_bank::{GeneralMidiDrumResolver, Resolve, SampleBankRef, SampleBankResolver};
pub use crate::schema::{
    album_schema, annotated_midi_event_schema, articulation_schema, composition_schema,
    degree_event_schema, direction_schema, dynamic_schema, dynamic_timeline_schema,
    event_decoration_schema, midi_event_schema, neume_core_protocol, pattern_schema,
    pitch_bend_event_schema, sample_bank_ref_schema, section_metadata_schema, section_schema,
    side_schema, time_pattern_schema, timeline_meter_schema, voice_schema,
};
pub use crate::section::Section;
pub use crate::section_metadata::SectionMetadata;
pub use crate::signal::{CcEvent, SegPoint, SignalSpec, VoiceField};
pub use crate::source_span::SourceSpan;
pub use crate::ticks::{BAR, EIGHTH, HALF, Meter, PPQ, QUARTER, SIXTEENTH, Ticks, WHOLE};
pub use crate::time_pattern::{Patternable, StreamQuery, StreamStep, TimePattern};
pub use crate::timeline::{Bpm, TickRange, TimelineError, TimelineMeter, TimelineSegment};
pub use crate::voice::Voice;
pub use crate::warp::{Warp, WarpCurve, WarpSegment};

/// Errors produced by `neume-core` constructors.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// A field landed outside its admissible range; for example a MIDI
    /// pitch above 127 or a velocity of 0.
    #[error("invalid field `{field}`: {reason}")]
    InvalidField {
        /// Name of the field that failed validation.
        field: &'static str,
        /// Human-readable reason; matches the axiom messages from the
        /// reference Python implementation.
        reason: String,
    },
}

/// Result alias used across the crate.
pub type Result<T> = std::result::Result<T, CoreError>;
