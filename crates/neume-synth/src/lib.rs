//! Built-in polyphonic, multi-timbral instrument for the neume runtime.
//!
//! `neume-synth` makes the system produce sound out of the box, with
//! no external MIDI / DAW setup. [`DefaultSynth`] consumes MIDI-shaped
//! events and renders interleaved stereo audio. It is owned by the
//! audio thread inside [`neume_live::LiveRuntime`]'s block function.
//!
//! Architecture: each MIDI channel carries a [`patch::Patch`] (a
//! display name plus a [`patch::PatchParams`] `Copy` parameter block);
//! channel 10 is the GM drum kit. Voices and FX are preallocated at
//! construction and never reallocated, satisfying real-time-safe
//! budgets: voices copy `PatchParams` on note-on without allocating.

#![doc(html_root_url = "https://docs.rs/neume-synth/0.2.0")]

pub mod drums;
pub mod env;
pub mod filter;
pub mod fm;
pub mod lfo;
pub mod osc;
pub mod patch;
pub mod presets;
pub mod sample;
pub mod synth;
pub mod tuning;
pub mod voice;
pub mod wavetable;

pub use drums::{DrumKind, DrumModifiers, DrumVoice, gm_map};
pub use env::{Adsr, AdsrParams};
pub use filter::{FilterMode, Svf};
pub use fm::{FmAlgorithm, FmConfig, FmOperator, FmVoice};
pub use lfo::Lfo;
pub use osc::{Oscillator, Waveform};
pub use patch::{FilterTopology, Patch, PatchParams, VoiceKindTag};
pub use presets::{lookup, names};
pub use sample::{SampleClip, SampleRegistry, SampleVoice};
pub use synth::{
    DRUM_CHANNEL, DRUM_VOICE_COUNT, DefaultSynth, EVENT_QUEUE_LEN, PitchBendRangeError, VOICE_COUNT,
};
pub use tuning::{BUILTIN_TUNING_NAMES, TuningTable};
pub use voice::{SubtractiveVoice, Voice, note_to_hz};
pub use wavetable::{WavetableRegistry, WavetableVoice};
