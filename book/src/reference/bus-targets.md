# Bus targets and routing

A *target* tells a voice where to send its events. Use `instrument` and
`percussion` for built-in sounds. Use `bus` for an external or plugin
target, a fixed channel, or a projection. A voice can also join a group
or feed a send.

## Target forms

```text
bus NAME [@ KEY=VAL,...] : <target>
bus NAME = EXPR                             -- the projection form (see below)
```

The optional `@ KEY=VAL,...` attribute block lives between the name and the colon. Common attributes:

| Attribute | Meaning |
| --- | --- |
| `ch=N` | Pin to MIDI channel `N` (1-16). |

The `osc` target additionally reads `host` and `port` attributes (see below).

### Built-in `synth` and `kit`

```neume
instrument pad = synth :warm_pad
percussion drums = kit :default
voice preview with synth :pluck = "c4 e4 g4 c5"
```

`instrument` routes pitched events through a named synth preset.
`percussion` routes named strokes and drum aliases through the built-in
General MIDI kit. Use `kit` or `kit :default` for this kit. Select the
individual sounds in the pattern with strokes such as `bd`, `sd`, and `hh`.
An inline `with` target is private to one voice. A `synth` target can select
a named preset and defaults to `:default`.
[Built-in synth presets](./synth-presets.md)

Pitch-frame quantization applies to `instrument` voices. The lowering pass
assigns runtime channels for both target types.

### Configure a kit

Name the kit, then map the strokes you want to change to individual drum
presets. Use the kit's name in any voice that plays it.

```neume
percussion hybrid = kit { bd: :kick808_bus, sd: :snare909_bus }
voice groove on hybrid = "bd [hh hh] sd hh"
```

Listen for the TR-808 kick on `bd` and the TR-909 snare on `sd`. The `hh`
strokes use the default kit's closed hi-hat. You can change the snare in
the kit declaration while keeping the groove intact. Aliases for the same
stroke share one key, so each key can appear once in the map.
[Individual drum presets](./synth-presets.md#drum-on-tonal-channel-presets)

The native synth and browser workbench apply the kit when they play the
stroke. Standard MIDI export carries the stroke's original note number.
Choose the receiving instrument's drum map when playing that MIDI on an
external device.

### `vst3`

```neume
bus prophet : vst3 '/Library/Audio/Plug-Ins/VST3/Prophet 5 V.vst3'
bus prophet : vst3 '/path' plugin 'Prophet5' preset 'Lead 1'
```

Loads a VST3 plugin from the given path. Optional `plugin 'CLS'` selects a specific plugin class inside the bundle (a VST3 bundle can contain multiple plugins); `preset 'NAME'` loads a named preset on instantiation.

The hosting runs in-process through the `vst3` crate; see [How-to: host CLAP and VST3 plugins](../how-to/host-plugins.md). Plugin parameters are reachable via `param BUS.PARAM_NAME = EXPR` and through the TUI's plugin pane (F9).

### `clap`

```neume
bus drum_machine : clap '/Library/Audio/Plug-Ins/CLAP/DrumMachine.clap'
bus drum_machine : clap '/path' plugin 'com.foo.DrumMachine' preset 'Pattern A'
```

Uses the same syntax as `vst3` with a CLAP plugin. Neume hosts it in-process
with `clack-host`. [CLAP host library](https://github.com/prokopyl/clack)

### `midi`

```neume
bus ext : midi 'IAC Driver Bus 1'
```

Sends the bus's MIDI events out through the named external MIDI port. The string is matched case-insensitively as a substring against available output ports; the first match wins. Use `neume midi list-outputs` to enumerate available ports.

### `device`

```neume
device dt = elektron.digitakt_ii { channel=1 }
bus drums : device 'dt'
```

Loads `elektron/digitakt_ii.toml` from the runtime's `devices/` profile directory, composes its `refines` chain, and routes the bus through the profile's output or duplex MIDI port role. The declaration's `channel` override wins; otherwise the profile's auto channel or first per-track channel is used. A quoted profile key can be used directly when no local declaration overrides are needed.

### `audio`

```neume
bus speakers : audio 'main'
```

Names a raw PCM-audio sink. The wiring check rejects MIDI-producing voices and MIDI input routes for this
target at load time.

### `osc`

```neume
bus osc_out : osc '/synth/cutoff'
bus osc_out @ host='127.0.0.1', port=57120 : osc '/synth/cutoff'
```

Sends the bus's events as OSC messages to the given address. The runtime opens one UDP `OscSink` per distinct remote endpoint and forwards each note to the bus's address as a single float argument: a note-on sends the note's velocity normalized to `[0, 1]`, and the matching note-off sends `0.0`, so the address behaves as a gate. The remote endpoint comes from the bus's optional `host` and `port` attributes (`@ host='127.0.0.1', port=57120`) and defaults to `127.0.0.1:57110` when a field is omitted. The address is normalized to begin with `/`, so `osc 'synth/cutoff'` and `osc '/synth/cutoff'` are equivalent.

## Projection form

```text
bus NAME = SOURCE [|> STEP ...]
```

A projection starts with an earlier bus and inherits its target and MIDI
channel. A bare name creates an alias. A pipeline adds processing for
voices routed to the projected bus. Voices routed to the source keep their
existing behavior.

```neume
bus drums @ ch=10 : synth 'default'
bus drum_alias = drums
bus loose_drums = drums |> humanize(4, 3)
bus pressed_drums = loose_drums |> compressor(ratio=4) |> limiter
voice beat on pressed_drums = "bd ~ bd ~"
```

Pattern transforms change the scheduled events. They run in pipe order
before any audio insert. Inserts take named parameters and process the
instrument output in both live playback and offline rendering. A MIDI or
OSC output carries events and has no local audio path for inserts.

A projection whose source or step cannot be resolved fails compilation
with a source location. Use sends and groups when multiple routes need
a shared return or submix. [DSP effects](dsp-effects.md) ·
[Write an effect chain](../how-to/write-effect-chain.md)

## Sends

### Send declaration

```text
send NAME : <effect> KW=V ...
```

Declares an FX return slot:

```neume
send room : reverb decay=2.2 damping=0.50 mix=1.0
send slap : delay  time=0.369 feedback=0.40
```

Each effect's parameter names are documented in [Reference: DSP effects](./dsp-effects.md).

### Send route

```text
send SOURCE -> TARGET [amount=DB] [mode=pre|post]
```

Routes a bus, voice, group, or another send into a target. The target is usually a previously-declared `send`:

```neume
send drums -> room amount=-18
send drums -> bus_comp amount=0
```

`amount` is the level in dB (default 0 = unity). `mode` is `pre` (pre-fader) or `post` (post-fader, default).

## Groups

```text
group NAME { MEMBER ... } [volume DB] [pan X] [mute] [solo]
group NAME submix { MEMBER ... } [volume DB] [pan X]
```

A VCA-style group: a shared fader and pan applied to its members. `submix` is the explicit keyword. Members are voice names, bus names, or other groups.

```neume
group drums_mix submix { hat_closed clap shaker } volume -17 pan 0.0
group bass      submix { sub } volume -9 pan 0.0
```

## Parameter mapping

```text
param HOST.PARAM_NAME = EXPR
```

Maps a value or modulator to a host parameter. `HOST` is a voice, bus, send, or group. `PARAM_NAME` is the parameter on the host (a synth field, a plugin parameter, a send mix amount, ...).

```neume
param pad.'Cutoff'  = lfo(rate=0.061, depth=0.020, center=0.040)
param sub.gain      = lfo(rate=2.033, depth=0.120000, center=0.493333, shape=saw)
param prophet.'Resonance' = 0.5
```

When the parameter is named with non-identifier characters (quotes, slashes), wrap in single-quoted string literal: `param send.'Dry/Wet' = 0.32`.
LFO `center` and `depth` are normalized against the target parameter's
declared range; constants use plain units. The sub example realizes a direct
gain range of `0.56..0.92` because synth gain spans `0.0..1.5`.

## See also

- [Reference: declarations](./declarations.md) for the full statement grammar.
- [Reference: DSP effects](./dsp-effects.md) for effect parameter signatures.
- [Reference: built-in synth presets](./synth-presets.md) for synth target presets.
