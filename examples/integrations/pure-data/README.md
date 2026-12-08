# Pure Data vanilla reference integration

Neume sends note onsets and releases over OSC to a Pure Data oscillator.
The patch sends controls back. Change the tempo in Pd and listen for
the built-in Neume voice and the Pd oscillator to follow it together.

The reference uses objects from Pure Data vanilla `0.56-5`, at
commit `f009fd8d7b537e209e09898d487fdf1bf547da2b` in the headless
load check.

## Files

Use [`neume-vanilla.pd`](neume-vanilla.pd) to see the oscillator
and controls, then open [`score.neu`](score.neu) to see where the
two voices go. `pure_data_edge` runs the score and reuses the live
runtime. Before it opens the ports, it checks `mapping.json` against
the score and the published controls. When changing an OSC path, update the corresponding score, mapping, or
patch entry so the paths still agree.
[Mapping](mapping.json) ·
[Rust host](../../../crates/neume-live/examples/pure_data_edge.rs)

## Signal and control paths

| From | To | Path | Payload |
| --- | --- | --- | --- |
| Neume's `pd_events` bus | Pd | `/neume/events/pulse` | One float from 0 to 1, or zero to close the gate |
| Pd | Neume transport | `/transport/play` | No arguments |
| Pd | Neume transport | `/transport/stop` | No arguments |
| Pd | Neume transport | `/transport/bpm` | One float, BPM |
| Pd | `neume_voice` synth | `/synths/neume_voice/cutoff` | One float, Hz |
| Pd | `neume_voice` mixer track | `/tracks/neume_voice/pan` | One float from −1 to 1 |

Pd's `oscformat` objects spell the canonical input paths as Neume
publishes and admits them. The output path comes from the score's
OSC bus.

## Fixed loopback ports

| Port | Listener | What goes through it |
| --- | --- | --- |
| `9000/UDP` | Neume | Control messages from Pd |
| `9011/UDP` | Pd | Pulse messages from the score |
| `5678/TCP` | Neume | OSCQuery metadata for the input paths |

The fixed ports let you quit either side and come back to the same
destination. If one is already in use, change it in the patch,
score or host as appropriate and in the mapping. The tests check
that the two ends still agree.

## Prerequisites

Install Pd vanilla `0.56-5` and build the Neume workspace. Use a
strict Neume audio profile for your device. The example profile
shows the fields, and `neume play --list-devices --json` gives you
the local device identity to put there.
[Example profile](../../audio/studio.example.toml) ·
[Audio profile reference](../../../book/src/reference/audio-profiles.md)

## Run the integration

Start Pd and turn DSP on.

```sh
pd examples/integrations/pure-data/neume-vanilla.pd
```

In another terminal, run the Neume edge from the repository root.
Replace `PROFILE.toml` with the path to the profile you prepared.

```sh
cargo run --release -p neume-live --example pure_data_edge -- PROFILE.toml
```

The edge prints the three addresses, starts transport, and waits
for Enter. You should hear a 220 Hz pulse from Pd's `dac~` and a
different voice, `neume_voice`, from the device in your Neume
profile. If you want both programs to use the same audio hardware,
give them compatible device settings. Each opens its own output.

Press `stop` in the patch and watch the event lamp. Press `play`
to hear the pulses again, then try changing BPM. The patch clips
BPM to 30 through 300 before sending it. `cutoff_hz` and `pan` act on the
built-in Neume voice and are clipped to 20 through 20,000 Hz and −1 to 1.

When you're diagnosing one side, use `connected` for the state of
Pd's UDP sender and the event lamp and `gate_velocity` to see
whether Neume's gate messages arrive. For whether Neume accepts an
incoming control, check its input snapshot.

## Inspect discovery

The patch uses the mapping so that it can run in vanilla Pd. To
look up a path's metadata separately, query the Neume edge.

```sh
curl 'http://127.0.0.1:5678/?HOST_INFO'
curl 'http://127.0.0.1:5678/transport/bpm'
curl 'http://127.0.0.1:5678/synths/neume_voice/cutoff'
```

You should see UDP port `9000` in `HOST_INFO`. The endpoint responses show the types, access rules, ranges, and units
that the OSC worker accepts. Check them when Pd shows `connected`
but the control has no effect.

## Restart behavior

### Restart Pd

Reopen the patch. It binds UDP `9011` again, and `loadbang` points
the sender at `9000`. The next event from Neume lights the lamp
as soon as Pd is listening.

### Restart Neume

Press Enter in the edge terminal and start it again with the same
profile. It binds `9000` and `5678` and resumes sending to `9011`.
The destination in Pd is still the same, so use `reconnect` only
if you changed it or previously disconnected.

### Observe health

In addition to the lamp, check `HOST_INFO` and Neume's OSC input
and OSCQuery snapshots. These let you distinguish a Pd sender that
has a local socket from one whose messages the application has
accepted.

## Explicit limits

### Pitch in the patch

Try changing a pitch in `pd_pulse`. The event still opens a 220 Hz
oscillator because the message carries normalized velocity and
uses zero for note-off. To change the note you hear in Pd, set a different oscillator frequency
in the patch.

### Timing of OSC messages

The patch fires on receipt of the immediate UDP message. For a
timestamped path, Neume's OSC input can translate incoming bundle
timetags into its pulse clock. The vanilla Pd patch's controls use
immediate messages.

### Tuning the two voices

Tuning applies to `neume_voice` inside Neume. The Pd oscillator uses
the fixed frequency because its event has only the gate value.

### Where to read live values

Reopen the patch and its number boxes go back to their defaults.
Neume's runtime owns the live values. The OSCQuery response serves
metadata and revision evidence. Use it to look up the range of a
control, then read the runtime when you need its current state.

## Validate the artifacts

Run the local tests from the root. They check score lowering, port
and endpoint agreement, OSCQuery metadata, one outbound datagram,
and the exact patch graph and digest. The third command checks
the score with the CLI you'd actually use.

```sh
cargo test -p neume-live --test pure_data_reference
cargo check -p neume-live --example pure_data_edge
cargo run -p neume-cli -- check examples/integrations/pure-data/score.neu
```

To check the Pd objects in the installed interpreter, load the patch
headlessly.

```sh
pd -nogui -noaudio -nomidi -stderr \
  -open examples/integrations/pure-data/neume-vanilla.pd
```

Stop with Ctrl-C. An unknown-object or bad-connection message points
at the patch graph. A bind error means to check which process owns
UDP `9011`. If you edit the score or patch, update its SHA-256 in
`mapping.json` and rerun the contract test.

## Acceptance evidence

The repository test exercises an outbound gate and the static and
runtime parts of the mapping. To observe inbound changes while
Neume plays, use the OSC input test with a persistent stereo
output. The test reports a skip if it can't open one.

```sh
cargo test -p neume-live --test osc_control_input
```

For the two sounds in the same room, run the Pd patch and Neume
edge together with your local profile.
