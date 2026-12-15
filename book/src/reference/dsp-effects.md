# DSP effects

An insert processes one track before its fader. A return processes
the sum of the sends routed to it. Use `fx TRACK : EFFECT KW=VALUE ...`
for an insert and `send NAME : EFFECT KW=VALUE ...` for a return.
The Workbench plays built-in inserts and send returns with static settings.
Try the stereo echo and room return on a two-voice rhythm.
[Hear an insert and a send](./browser-runtime.md#hear-an-insert-and-a-send)

Sources live under [`crates/neume-dsp/src/`](https://github.com/neume-lang/neume/tree/main/crates/neume-dsp).

## Effect surface

| Effect or analysis | DSL keyword | Where it runs | Rust params |
| --- | --- | --- | --- |
| Reverb | `reverb` | Insert or return | `ReverbParams` |
| Delay | `delay` | Insert or return | `DelayParams` |
| Compressor | `compressor` | Insert or return | `CompressorParams` |
| EQ (8-band) | `eq` | Insert or return | `EqEightParams` / `BandParams` |
| Saturator | `saturator` | Insert or return | `SaturatorParams` |
| Limiter | `limiter` | Insert or return | `LimiterParams` |
| Bit crusher | `bit_crush` | Return | `BitCrushParams` |
| Coarse pitch | `coarse_pitch` | Return | `CoarsePitchParams` |
| Formant | `formant` | Return | `FormantParams` |
| LUFS | | Meter | `LoudnessMeter` |
| Spectrum | | Meter | `SpectrumParams` |

## Per-effect parameters

### Reverb (FDN)

```neume
send room : reverb decay_s=2.2 damping=0.50 width=0.95 predelay_ms=30 mix=1.0
```

| Param | Range | What it controls |
| --- | --- | --- |
| `decay_s` | 0.05..30 seconds | Reverberation time. |
| `damping` | 0.0..1.0 | High-frequency damping (0 = bright, 1 = dark). |
| `width` | 0.0..1.0 | Stereo width of the reverb tail. |
| `predelay_ms` | 0..250 ms | Pre-delay before the wet signal starts. |
| `mix` | 0.0..1.0 | Dry / wet ratio. |
| `size` | 0.0..1.0 | Room size (network density). |

Feedback Delay Network reverb with eight delay lines, randomised pre-delays, low-pass damping in the feedback path.

### Delay

```neume
send slap : delay time_l_s=0.369 time_r_s=0.46 feedback=0.40 cross_feed=0.30 lp_hz=5000 hp_hz=200 mix=1.0
```

| Param | Range | What it controls |
| --- | --- | --- |
| `time_l_s`, `time_r_s` | 0.001..5 seconds | Left and right delay times. |
| `feedback` | 0.0..0.99 | Feedback amount. |
| `cross_feed` | 0.0..0.99 | Ping-pong cross-feedback. |
| `lp_hz` | 200..20000 | Low-pass cutoff in the feedback loop. |
| `hp_hz` | 10..5000 | High-pass cutoff in the feedback loop. |
| `mix` | 0.0..1.0 | Dry / wet ratio. |

A MIDI controller can drive `feedback` on a delay return. Use a checked
mapping to cap the upper end of the knob's travel.
[MIDI controls for sound effects](checked-effects.md#midi-controls-for-sound-effects)

### Compressor

```neume
send bus_comp : compressor threshold_db=-14 ratio=2.0 knee_db=10 attack_ms=20 release_ms=100
```

| Param | Range | What it controls |
| --- | --- | --- |
| `threshold_db` | -60..0 dB | Compression threshold. |
| `ratio` | 1..20 | Compression ratio. |
| `knee_db` | 0..24 dB | Soft-knee width. |
| `attack_ms` | 0.1..200 ms | Attack time. |
| `release_ms` | 1..2000 ms | Release time. |
| `makeup_db` | -24..24 dB | Make-up gain. |
| `mix` | 0..1 | Dry / wet ratio. |

### EQ (8-band)

```neume
send eq_return : eq band1_freq_hz=60 band1_q=0.7 band1_gain_db=2.5 output_gain_db=-3
```

For each band `N` from 1 through 8, the DSL accepts
`bandN_freq_hz` (10..20000 Hz), `bandN_q` (0.05..18), and
`bandN_gain_db` (-24..24 dB). `output_gain_db` also accepts
-24..24 dB. Use the typed Rust `BandParams` to select mode and enable
individual bands. The numeric DSL fields preserve the configured
mode and enabled state.

### Saturator

```neume
send drive : saturator drive_db=6 output_db=-2 mix=0.8
```

| Param | Range | What it controls |
| --- | --- | --- |
| `drive_db` | 0..24 dB | Input gain into the nonlinearity. |
| `output_db` | -24..12 dB | Output gain. |
| `mix` | 0.0..1.0 | Dry / wet ratio. |

Use Rust `SaturatorParams` to choose the curve and oversampling.

### Limiter

```neume
send master_limit : limiter ceiling_db=-0.3 lookahead_ms=2 release_ms=50
```

| Param | Range | What it controls |
| --- | --- | --- |
| `ceiling_db` | -24..0 dB | Peak ceiling. |
| `lookahead_ms` | 0..20 ms | Lookahead time. |
| `release_ms` | 1..1000 ms | Release time. |

### Bit crusher

```neume
send crush : bit_crush bits=8 decim_rate=2
```

| Param | Range | What it controls |
| --- | --- | --- |
| `bits` | 1..24 | Quantization bit depth. |
| `decim_rate` | 1..64 | Sample-hold rate divisor. |

### Coarse pitch

Use `semitones` (-24..24) to set the shift on a `coarse_pitch` return.

### Formant

Use `q` (0.1..24) to set the resonance of a `formant` return.
Rust hosts can configure the individual formant frequencies and gains
through `FormantParams`.

### LUFS meter

Read-only EBU R128 momentary / short-term / integrated LUFS plus true-peak. Used by the TUI's F11 overlay and by `neume meter`. Constants (`BLOCK_MOMENTARY_S`, `BLOCK_SHORT_TERM_S`, etc.) match the R128 specification.

### Spectrum

Read-only FFT analyser. Parameters: `fft_size` (default 2048), `hop` (default 1024), `weighting` (`:linear`, `:a`, `:k`). Used by the TUI's F10 overlay.

## Effect chain

Use a series of `fx` declarations to build an insert chain.

```neume
voice drums with kit :default = "bd ~ bd ~"
fx drums : compressor threshold_db=-14 ratio=2
fx drums : saturator drive_db=6
fx drums : limiter ceiling_db=-1
```

The runtime processes inserts in source order. Use a send to share an
effect across tracks.
[`EffectChain`](https://github.com/neume-lang/neume/blob/main/crates/neume-engine/src/effect.rs)

## See also

- [Reference: bus targets](./bus-targets.md) for the `send` declaration form.
- [Reference: declarations](./declarations.md) for the `send -> SEND amount=DB` route form.
- [How-to: write an effect chain](../how-to/write-effect-chain.md).
