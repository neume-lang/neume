# Connect a host or device

The Cycle Flower fixture lets a host play two interlocking parts and trace
each note to its role. The Yaman in Teental fixture lets you compare a tuned
render with a projection to semitone keys.

| What you want to do | Interface | Owner |
| --- | --- | --- |
| Inspect a role or edit a sounding score | Revision-pinned query or checked edit | [Application port](application-control.md) |
| Play a prepared preview in an audio callback | Validated NEUB packets, caller-owned buffers, and sample frames | [Prepared render batches](../explanation/scheduling-and-rt-safety.md#browser-render-batches) and the C SDK |
| Use a controller or an external instrument | Port and parameter mappings | [Device profiles](device-profiles.md), [MIDI input](../how-to/route-midi-in.md), and [MIDI output](../how-to/route-midi-out.md) |
| Open a score in another DAW | MIDI for notes, WAV for rendered sound, an interchange receipt for the boundaries | [File formats](file-formats.md) and [stem rendering](offline-stems.md) |

## Checked effects across hosts

The override score makes a temporary change to a MIDI reading while a
suspended computation runs. Neume checks the effect row and runs the
elaborator while preparing the score. A native controller event later
reads the prepared table.
[Rehearse the override](../how-to/rehearse-effect-handlers.md) ·
[Elaborators](checked-effects.md#elaborators)

| Surface | What it receives |
| --- | --- |
| CLI, TUI, and application control | A prepared schedule or a diagnostic. Editing the override can replace the mapping table even when the notes stay the same. The TUI keeps the last accepted session when an edit fails. |
| CLAP, VST3, and built-in DSP | Parameter events through the native plugin or effect route. |
| Browser and C SDK renderers | Prepared events and parameter data. Use native session routes for a performance driven by physical MIDI or CV. |
| MIDI, MPE, WAV, and notation files | The materialized notes or sound supported by each export. Keep the source with the export to carry the mapping, handler, and elaborator. |
| Editable AT Protocol records | The written operations, rows, handlers, and bindings. The recipient prepares the score against their registry and provider attachments. |

## Runtime providers

Read a device calibration or application file before preparing the
score. Bind the result to provider and handler keys with
`RuntimeProviders::bind`, then attach it to the
`ApplicationCompositionRoot`. A provider receives portable arguments
and returns one checked value per operation. Keep the input file with
the score so another host can reproduce the mapping.

The standard application, including the CLI, TUI, and language server,
attaches `org.neume.midi` with handler `range.v1`. To try a custom
attachment, run the host example with a JSON array containing 128
values. The score routes CC 74 through the curve. Compare the printed
outputs for a half-range curve and then try a descending curve. The
checked law reports the first adjacent CC pair that falls.
[Run the foreign-provider example](https://github.com/neume-lang/neume/tree/main/examples/integrations/foreign-midi)

The host runs both the law and the mapping against the same provider
snapshot. Recompile if the calibration changes. A completed law check
records its domain and comparison count in the elaborated program.
Performance replay prepares the source using the host's bindings before
it applies the recorded commands. A WebAssembly application can attach
its own compatible provider at preparation.
[Foreign handlers and checking laws](checked-effects.md#foreign-handlers)

## Perform with MIDI or CV

Use a physical or virtual MIDI port for a controller, DAW, or Max patch.
Open Call and Weave and send CC 21 and 22 to the score's input. Both
gestures share the state of that route block. The native launcher
receives a scene choice and the delay receives its mapped parameters.
The score keeps interval and rhythm edits in lenses, which run while
preparing the table. Watch the scene grid and the parameter pane in
the TUI. An OSCQuery client can inspect the macro bindings under
`/performance`.
[Two-knob rehearsal](../how-to/route-midi-in.md#play-a-shared-two-knob-macro)

To take the latest control value at each bar start, add `on downbeat` to
the MIDI binding. Downbeat Reply also accepts a CV input, calibrated
between two measured levels. Use a native audio profile for the
DC-coupled interface and select its physical capture channel in the
score. Both bindings dispatch the same gesture. The output clock supplies
the bar boundary, including when a separate device supplies the CV.
[Patch CV or MIDI](../how-to/route-cv-in.md)

Link can set the session clock. OSC can run transport and send values to
writable endpoints. For a typed macro gesture, send MIDI CC through the
named port or use the score's CV binding. OSCQuery exposes gesture
bindings as read-only descriptions. An editable program keeps those
bindings. A prepared export plays the score's materialized music.
[OSC control input](osc-control-input.md) ·
[Ableton Live](../how-to/control-neume-from-ableton-live.md) ·
[Hosted plugins](../how-to/host-plugins.md)

## Shared prepared previews

A *prepared preview* is a bounded window of the schedule that a host can
play without compiling the score on the audio thread. The binary packets
carry sample frames, voice handles, notes, and selected parameter values.
The fixture manifest identifies the source, registry, and render profile
by digest. For a particular note, follow `owner_origins` into
`owner.materializations` to read its concrete role, abstract origins, and
derivation.

Use the 12-EDO Yaman preview for a target that accepts semitone keys. Its
manifest records each projected pitch's signed error in millicents. A host
that supplies the named `sruti_22` tuning to the native renderer can use
the tuned packets instead. Those also include the `gat.cutoff` values
sampled at 100 Hz. The host admits complete packets on the control side and
passes two caller-owned sample buffers to each render call.

Run the C ABI and packet decoder conformance from the repository root.

```sh
examples/integrations/shared/check.sh
```

This regenerates the fixtures, compares them with the checked-in bytes,
decodes the packets in C, and exercises the native ABI at 44.1 and 48 kHz.
The SDK guide gives the packet layout, reset, silence, and buffer rules.
[Shared SDK and fixtures](https://github.com/neume-lang/neume/tree/main/examples/integrations/shared)

## Standalone Max

Build the companion with `cargo build --locked -p neume-control --example
max_loopback`. Open `neume.maxpat` in standalone Max and select the
companion executable and an audio profile. You can open either score,
inspect its roles, discover control addresses with OSCQuery, and play or
stop it over loopback OSC.

Try the **edit** action on Cycle Flower. The companion applies checked
edits over its inherited JSON-RPC process pipe, reads the new sounding
text, then replays the old request. You should see
`stale_document_revision` on that last request. The separate
`neume.preview~` external runs the prepared frame packets in an MSP
callback.
[Max patch, companion, and external](https://github.com/neume-lang/neume/tree/main/examples/integrations/max)

## VCV Rack

With a stock patch, send the supplied MIDI through a virtual port and
select that port on the patch's MIDI-CV modules. The MIDI player supplies
transport and tempo. Use the patch's channel map to assign the voices.
The optional Score CV module instead reads a prepared schedule and emits
pitch, gate, and velocity CV. Its pitch output uses the fixed 12-EDO
projection. You can compare each gate boundary with the packet's
sample-frame timing.
[VCV Rack patches and module](https://github.com/neume-lang/neume/tree/main/examples/integrations/vcv-rack)

## JUCE

The reference processor links the native SDK through a C++ wrapper. It
prepares the selected preview before processing audio, then advances it
using the host's stereo callback buffers. Its state records which of the
two score fixtures you selected. Build the Standalone app or VST3 with
the supplied CMake project. The CTest probe compares its renders with the
direct SDK output at 44.1 and 48 kHz.
[JUCE processor and build instructions](https://github.com/neume-lang/neume/tree/main/examples/integrations/juce)

## DAW handoffs

Generate handoffs for both scores with an installed copy of the CLI.

```sh
output=$(mktemp -d)
python3 examples/integrations/daw/prepare.py --neume /path/to/neume "$output/transfer"
```

Use the MIDI or MPE files for note editing, or open the REAPER project
for one MIDI item per voice. The DAWproject 1.0 file carries the aligned
stereo contributions from the same three-second window as the master.
Read `handoff.json` for the source digest, the output layout, and the
target-specific export diagnostics.
[DAW handoff generator](https://github.com/neume-lang/neume/tree/main/examples/integrations/daw)
