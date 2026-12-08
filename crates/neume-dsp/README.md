# neume-dsp

`neume-dsp` processes audio samples for live playback and offline rendering.
It also supplies meters for the resulting signal.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

An `EffectChain` processes stereo samples at the stream's sample rate.
It holds the filters' and delays' processing state and accepts parameter
changes during playback.

## Highlights

- Parametric EQ, compressor, FDN reverb, delay, saturator, and limiter.
- Bit crushing, coarse pitch, formant filtering, and chain composition.
- LUFS, true-peak, spectrum, and waveform analysis.
- Parameter automation designed for real-time use.

## Use

Construct `EffectChain::new` with the rate of your stream. Use `set_param`
with the appropriate `ChainTarget`. For instance, `HpfCutoff` sets cutoff
in Hz. The chain tests show how to pass a sample through with the defaults
and how the result changes after setting a parameter.
[Chain and unit tests](src/chain.rs) ·
[Declare an effect chain in a score](../../book/src/how-to/write-effect-chain.md)

## Boundaries

These effects operate on the audio stream. To alter MIDI events before they
reach an instrument, use a pattern transform. The runtime hosts external
plugin effects.

## Documentation

See the [DSP effect reference](../../book/src/reference/dsp-effects.md) and
[Write an effect chain](../../book/src/how-to/write-effect-chain.md).

[MIT license](../../LICENSE)
