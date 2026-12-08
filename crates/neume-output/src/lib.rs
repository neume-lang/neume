//! File-format writers for neume patterns.
//!
//! Ships writers for Standard MIDI File, MPE microtonal MIDI, MusicXML 4.0,
//! and Reaper `.rpp`. Lilypond emission lives in
//! `neume-foreign::pattern_to_lilypond` (grammar-driven AST emission via
//! panproto-parse).

#![doc(html_root_url = "https://docs.rs/neume-output/0.2.0")]

pub mod control;
pub mod midi;
#[cfg(feature = "mpe")]
pub mod mpe;
pub mod musicxml;
pub mod report;
pub mod rpp;

pub use crate::control::{ControlEvent, ControlPattern};
pub use crate::midi::{
    MidiMetadata, MidiPitchGestureOptions, MidiWriteError, TempoChange, encode_multi_voice_midi,
    write_midi, write_midi_with_metadata, write_midi_with_metadata_and_bends,
    write_midi_with_metadata_and_gestures, write_multi_voice_midi,
};
#[cfg(feature = "mpe")]
pub use crate::mpe::{
    MpeGestureRealization, MpePitchGestureOptions, MpeWriteError, realize_mpe_gestures,
    realize_mpe_gestures_with_options, write_mpe, write_mpe_with_metadata,
};
pub use crate::musicxml::{
    MusicXmlError, MusicXmlOptions, encode_multi_voice_musicxml,
    encode_multi_voice_musicxml_with_extent, write_multi_voice_musicxml, write_musicxml,
    write_musicxml_with_composer,
};
pub use crate::report::{
    EXPORT_REPORT_SCHEMA_VERSION, ExportReport, ExportReportError, ExportSupportStatus,
    ExportTarget, ExportVoiceFacts, TargetDiagnostic, TargetDiagnosticDescriptor, VoiceLimit,
};
pub use crate::rpp::{RppOptions, write_rpp};
