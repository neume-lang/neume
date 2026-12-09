# Built-in synth presets

Each built-in preset is a `Patch` constant. In Rust, use
`lookup(name) -> Option<Patch>` to look it up.
[Preset definitions](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/presets.rs)

An instrument binds to a preset with a registry symbol:

```neume
instrument pad = synth :warm_pad
```

An unknown name returns `None` from `lookup` and reports
`available presets: ...` when the score loads.

## Categories

| Category | Presets |
| --- | --- |
| **Default** | `default` |
| **Acoustic emulation** | `piano`, `epiano` (aliases `e_piano`, `rhodes`), `organ`, `strings`, `brass`, `choir`, `pluck`, `bell` |
| **Subtractive synth** | `pad`, `lead`, `bass`, `synth`, `sawtooth_pad`, `harmonic_bell`, `square_lead`, `hollow_flute`, `piano_hit`, `bass_pluck` |
| **Flagship subtractive (unison + drive + ladder)** | `supersaw`, `deep_bass`, `warm_pad`, `analog_strings`, `acid_bass`, `soft_lead`, `micro_pluck`, `glass_bell`, `reese_bass`, `vocal_stab`, `ambient_drone` |
| **6-operator FM (DX7-style algorithms)** | `fm_epiano` (alias `dx_epiano`), `fm_bell`, `fm_brass`, `fm_bass`, `fm_marimba`, `fm_organ`, `fm_bell_chain` |
| **Wavetable / morphing** | `morph_pad`, `morph_lead`, `vowel_pad`, `pwm_bass`, `evolving_bell` |
| **Drum-on-tonal-channel** | `kick909_bus`, `kick808_bus`, `kick_acoustic_bus`, `snare909_bus`, `snare_acoustic_bus`, `clap909_bus`, `hat_closed_808_bus`, `hat_open_808_bus` |

## Flagship subtractive presets

These presets use up to seven unison voices, per-voice drift, a ladder
or state-variable filter, and pre-drive saturation.

| Preset | Description |
| --- | --- |
| `supersaw` | 7-voice unison saw stack, 14 ct detune, 0.95 stereo spread. The wide-pad sound. |
| `deep_bass` | Sine + sub-octave-sine ladder bass, cutoff 320 Hz, drive_pre 0.18. The Moog-ladder bass for microhouse / dub. |
| `warm_pad` | 5-voice unison saw stack, 6 ct detune, voice_drift 0.45, slow LFO on cutoff. The Rominimal pad. |
| `analog_strings` | Saw + saw octave-up, fast attack envelope, gentle filter mod. |
| `acid_bass` | Saw + square, high resonance, big filter envelope. The Roland TB-303 sound. |
| `soft_lead` | Triangle + sine, slow attack, gentle filter. |
| `micro_pluck` | Short envelope, ladder filter, percussive. |
| `glass_bell` | Detuned sines + FM, high bell tone. |
| `reese_bass` | Two detuned saws beating; the dnB / dub bass. |
| `vocal_stab` | Resonant filter + formant, brief envelope. |
| `ambient_drone` | 7-voice supersaw drone, 14 ct unison, voice_drift 0.65, pink noise. Felt-not-heard atmosphere. |

## FM presets

These presets use six FM operators with an envelope per operator.
[FM implementation](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/fm.rs)

| Preset | Algorithm | Sound |
| --- | --- | --- |
| `fm_epiano` | Algorithm 5 (the canonical E.PIANO 1 algorithm) | DX7 electric piano with 14:1 bell-tine modulator on Op2. Velocity-sensitive: mellow on soft, bell on hard. |
| `fm_bell` | Algorithm 14 | Bright bell tones. |
| `fm_brass` | Algorithm 22 | FM brass stack. |
| `fm_bass` | Algorithm 28 | FM bass. |
| `fm_marimba` | Algorithm 1 | Marimba percussion. |
| `fm_organ` | Algorithm 11 | Tonewheel organ stack. |
| `fm_bell_chain` | Algorithm 7 | Chained-modulator bell. |

## Wavetable presets

Multi-frame morphing wavetables; implementation in [`crates/neume-synth/src/wavetable.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/wavetable.rs).

| Preset | Behaviour |
| --- | --- |
| `morph_pad` | Morphs between sine, triangle, saw, square wavetables over the LFO cycle. |
| `morph_lead` | Lead with mod-wheel-controlled morph between wavetable frames. |
| `vowel_pad` | Formant wavetable cycling vowels A, E, I, O, U. |
| `pwm_bass` | Pulse-width-modulated bass with LFO depth. |
| `evolving_bell` | Bell timbre that morphs frame over its decay. |

## Drum-on-tonal-channel presets

These wrap one of the engine's drum patches (defined in [`crates/neume-synth/src/drums.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/drums.rs)) as a tonal-channel preset, so a single drum can live on its own bus with dedicated MIDI channel + sends:

| Preset | Drum patch |
| --- | --- |
| `kick909_bus` | TR-909 kick |
| `kick808_bus` | TR-808 kick |
| `kick_acoustic_bus` | Acoustic kick |
| `snare909_bus` | TR-909 snare |
| `snare_acoustic_bus` | Acoustic snare |
| `clap909_bus` | TR-909 clap |
| `hat_closed_808_bus` | TR-808 closed hat |
| `hat_open_808_bus` | TR-808 open hat |

Trigger with any note number on the bus: the preset routes through the drum patch regardless of the played pitch. Useful for putting the kick on its own group / send chain (the canonical microhouse mix decision; see the [microhouse tutorial](../tutorials/03-microhouse/01-foundations.md)).

Assign these presets to strokes in a named kit. With `:kick808_bus`
assigned to `bd`, that stroke plays the 808 kick wherever it occurs in the groove.
[Configure a kit](./bus-targets.md#configure-a-kit)

## See also

- [Reference: bus targets](./bus-targets.md) for `instrument`, `percussion`, and inline `with` targets.
- [Reference: declarations](./declarations.md) for the `param` and drum-modifier surface.
- Implementation: [`crates/neume-synth/src/presets.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/presets.rs).
