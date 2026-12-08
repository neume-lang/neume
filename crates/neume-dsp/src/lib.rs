//! Built-in audio effects for neume.
//!
//! Each effect lives in its own module:
//!
//! - [`eq`] - eight-band parametric EQ built on topology-preserving
//!   transform state-variable filters.
//! - [`compressor`] - feedforward compressor with peak / RMS detector
//!   and soft knee.
//! - [`reverb`] - feedback delay network reverb with an 8x8 Hadamard
//!   feedback matrix.
//! - [`delay`] - stereo delay with cross-feed (ping-pong) and a
//!   filtered feedback loop.
//! - [`saturator`] - waveshaper with selectable curve and optional
//!   2x oversampling.
//! - [`limiter`] - lookahead peak limiter with dual-pass envelope
//!   smoothing.
//!
//! Every effect operates on stereo interleaved `f32` buffers and is
//! parameterised by a single `Params` struct that can be edited
//! atomically from the control thread; the audio thread reads the
//! cached coefficients without locking. None of the effects allocate
//! during processing.

#![doc(html_root_url = "https://docs.rs/neume-dsp/0.2.0")]

pub mod automate;
pub mod bit_crush;
pub mod chain;
pub mod coarse_pitch;
pub mod compressor;
pub mod delay;
pub mod eq;
pub mod formant;
pub mod insert;
pub mod limiter;
pub mod lufs;
pub mod reverb;
pub mod saturator;
pub mod spectrum;

pub use bit_crush::{BitCrush, BitCrushParams};
pub use chain::{ChainTarget, EffectChain};
pub use coarse_pitch::{CoarsePitch, CoarsePitchParams};
pub use compressor::{Compressor, CompressorParams, DetectorMode};
pub use delay::{Delay, DelayParams, MAX_DELAY_SECONDS};
pub use eq::{BANDS, BandMode, BandParams, EqEight, EqEightParams};
pub use formant::{FormantFilter, FormantParams, Vowel};
pub use limiter::{Limiter, LimiterParams};
pub use lufs::{LUFS_FLOOR, LoudnessMeter};
pub use reverb::{Reverb, ReverbParams};
pub use saturator::{Curve, Saturator, SaturatorParams};
pub use spectrum::{Spectrum, SpectrumFrame, SpectrumParams, Weighting};

/// Flush a recursive filter or feedback state to zero once it drops
/// into the denormal range. Denormal floats force the FPU onto a slow
/// microcode path, so a recursive processor whose input has gone
/// silent (a reverb or delay tail decaying toward zero) would spike
/// CPU as its state lingers in denormal magnitudes. Snapping the
/// state to zero below `1e-20` keeps the loop on the fast path with no
/// audible effect (the threshold is 100 dB below the -60 dB tail end).
#[inline]
#[must_use]
pub(crate) fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1e-20 { 0.0 } else { x }
}
