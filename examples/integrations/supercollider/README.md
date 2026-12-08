# SuperCollider 3.14.1 reference integration

Three Neume voices trigger three sounds in SuperCollider. The language
script gives each voice a `SynthDef` and a node. A fourth voice plays
inside Neume so you can hear the synth and mixer controls sent by `sclang`.

Use SuperCollider `3.14.1`, tag `Version-3.14.1` at
`426edf6d8742e1cc3bd85b51ca0c4e595d37a903`. The language script
checks the version. The repository tests check the locked files
and message paths, and the live smoke starts both SuperCollider
processes and the Neume edge.
[SuperCollider downloads](https://supercollider.github.io/downloads) ·
[Release repository](https://github.com/supercollider/supercollider/releases)

## Files

| File | When to look there |
| --- | --- |
| [Score](score.neu) | To see the four voices and three OSC destinations |
| [Language script](adapter/neume-supercollider.scd) | To see how the synth nodes are made and how controls and reconnect work |
| [Adapter profile](adapter/profile.json) | To check the release, ports, node and synth names, timings, and represented values |
| [Project spec](project.neume-spec.toml) and [lock](project.neume-lock.json) | To see which score and adapter bytes the edge verifies before opening audio or sockets |
| [Rust edge](../../../crates/neume-cli/examples/supercollider_edge.rs) | To see how the live runtime and OSCQuery are set up |
| [Smoke runner](smoke.py) and [interpreter probe](smoke.scd) | To run playback, control, and restart checks together |

## Architecture

The Neume runtime sends a note to `sclang`, which routes it to a
`scsynth` node. In the other direction, `sclang` sends messages to
Neume's controls. Use OSCQuery to inspect those paths.

```text
score.neu
  Neume LiveRuntime
    existing OSC event worker, UDP 9012
      sclang OSCdef mappings
        scheduled sendBundle, 50 ms
          scsynth group 2000
            nodes 2101, 2102, 2103

sclang helper functions
  canonical OSC paths, UDP 9000
    existing OscControlInput
      one EndpointPublication
        LiveRuntime transport, synth, and mixer owners
        existing OSCQuery metadata, TCP 5679
```

The spec treats the score as a module root and the adapter
directory as project content. The lock records both files
under `adapter/`.

## Fixed loopback ports

| Port | Listener | What goes through it |
| --- | --- | --- |
| `9000/UDP` | Neume | `sclang` transport, synth, and mixer controls |
| `9012/UDP` | `sclang` | Neume gates for the three external voices |
| `57111/UDP` | `scsynth` | Messages for the synthesis server |
| `5679/TCP` | Neume | OSCQuery metadata for the input namespace |

If you need to move a port, change both peers and the profile.
The reference tests check that the endpoints agree.

## Explicit synth and node mapping

| Neume voice | OSC path | Synth | Group | Node | Frequency | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| `sc_bass` | `/neume/sc/bass` | `neumeBass` | `2000` | `2101` | C3, `130.812782650` Hz | `0.18` |
| `sc_bell` | `/neume/sc/bell` | `neumeBell` | `2000` | `2102` | G3, `195.997717991` Hz | `0.12` |
| `sc_air` | `/neume/sc/air` | `neumeAir` | `2000` | `2103` | E4, `329.627556913` Hz | `0.08` |

The example reserves these identifiers for client zero. It
uses `maxLogins=1`, so give a second client its own synthesis
server.

## Canonical controls back into Neume

Once both processes are up, try the functions below in `sclang`.
They're defined in the support file and send to the endpoints
published by the running instance of Neume.

| Function | Path | Payload |
| --- | --- | --- |
| `~neume[\play].value` | `/transport/play` | No arguments |
| `~neume[\stop].value` | `/transport/stop` | No arguments |
| `~neume[\bpm].value(104)` | `/transport/bpm` | One OSC float |
| `~neume[\cutoff].value(2200)` | `/synths/neume_voice/cutoff` | One OSC float, Hz |
| `~neume[\pan].value(-0.3)` | `/tracks/neume_voice/pan` | One OSC float |

If one of the controls has no audible effect, try its metadata
endpoint. The response gives the accepted type and range.

```sh
curl 'http://127.0.0.1:5679/?HOST_INFO'
curl 'http://127.0.0.1:5679/transport/bpm'
curl 'http://127.0.0.1:5679/synths/neume_voice/cutoff'
curl 'http://127.0.0.1:5679/tracks/neume_voice/pan'
```

## Prerequisites

Install the named SuperCollider release, build the Neume
workspace, and make a strict output profile for `neume_voice`.
Use `neume play --list-devices --json` to find the persistent
device identity for your machine.
[Profile example](../../audio/studio.example.toml) ·
[Audio profiles](../../../book/src/reference/audio-profiles.md)

## Start a private server

Start Neume from the workspace root and give it your profile.

```sh
cargo run --release -p neume-cli --example supercollider_edge -- PROFILE.toml
```

In another terminal, run the language script in `start` mode.

```sh
sclang examples/integrations/supercollider/adapter/neume-supercollider.scd start
```

It binds `9012` and boots `scsynth` on `57111`, then loads the
three definitions and creates group `2000` and its nodes.
Once the graph is installed, listen for the bass, bell, and air
as their Neume voices send gates. Set `NEUME_SC_OUTPUT_DEVICE`
if you want the private server to use a device other than
SuperCollider's default.

## Attach to an existing server

To manage the synthesis process yourself, start it with this command.

```sh
scsynth -u 57111 -B 127.0.0.1 -i 0 -o 2 -z 64 -l 1
```

Use `attach` in the interpreter.

```sh
sclang examples/integrations/supercollider/adapter/neume-supercollider.scd attach
```

The script takes client zero, checks status, and installs the
same definitions and nodes as in start mode. When you run
`~neume[\shutdown].value`, it frees them and leaves your
`scsynth` process running.

## Timing and latency

Each source message arrives as an immediate velocity gate.
The language script uses `Server.sendBundle` to give
`scsynth` 50 ms of scheduling headroom, with a 64-frame server
block. The result is a delay at this edge relative to packet
arrival. If you need the time from Neume's initial event to
sound from the device, measure that complete path on the
machine you use.

## Tuning and gesture policy

A bass event opens a gate at C3 with amplitude equal to its velocity
times 0.18. A zero velocity closes the gate. The air synth also uses attack and release
envelopes, while the bell turns a positive gate into a
short strike. All three frequencies use 12-EDO at A4 = 440
Hz and each routed voice in the source uses its mapped pitch.

## Lifecycle and restart behavior

If the private server stops, `ServerQuit` reports the loss
and the script boots a replacement on the same port. In
attach mode, restart the server yourself, then evaluate the
reconnect function.

```supercollider
~neume[\reconnect].value;
```

When you restart Neume, the language process can stay on
`9012`. The new Neume process binds the same control and
discovery ports. Read the language process status while
you try either restart.

```supercollider
~neume[\status].value;
```

When you finish, free the nodes, group, and mapped `OSCdef`
objects.

```supercollider
~neume[\shutdown].value;
```

In start mode this also shuts down the server it booted.

## Run the live smoke

Choose a strict Neume profile and an idle output device.
A silent loopback works because the smoke observes the
server's waveform internally. Run the modes one at a time
because they share the ports.

```console
cargo build --locked -p neume-cli --example supercollider_edge
python3 examples/integrations/supercollider/smoke.py start \
  --neume target/debug/examples/supercollider_edge \
  --profile PROFILE.toml --device 'OUTPUT DEVICE'
python3 examples/integrations/supercollider/smoke.py attach \
  --neume target/debug/examples/supercollider_edge \
  --profile PROFILE.toml --device 'OUTPUT DEVICE'
```

Use `--sclang` and `--scsynth` when the binaries are
outside `PATH`. For an unpacked macOS app you can also give
`--plugins` the external server's plug-in directory.

The test follows the three gate streams and checks for
nonzero server audio before and after a restart. It also
checks that Neume sounds its own voice, observes play, stop,
tempo, and pan, and accepts eight control messages, including
cutoff. Attach mode checks that shutdown leaves its external
server running. The runner prints the directory for its logs.

With the official 3.14.1 binaries on Apple Silicon and BlackHole
2ch, both modes produced nonzero audio after restart. The
Neume runtime recorded 114 BPM and pan −0.35 in each mode.

## Explicit limits

The gates carry velocity and are sent immediately. To change
the pitch of a voice in this example, edit its frequency
mapping and use that pitch in the score. That contract also
means the exported controls do not describe source beat
positions, tunings, MPE, bends, or other continuous gestures.
OSCQuery gives you metadata and Neume owns the current live
values. Each process opens its own audio output. Use external
routing if you want to combine them. The profile records the
values and timing used here.
[SuperCollider profile](adapter/profile.json)

## Repository validation

These commands check the locked artifacts, score lowering,
OSC paths and datagrams, frequencies, node identity, lifecycle
rules, and the controls published through OSCQuery. They use
the workspace and run without starting a synthesis server.

```sh
cargo test -p neume-cli --test supercollider_reference
cargo check -p neume-cli --example supercollider_edge
cargo run -p neume-cli -- check examples/integrations/supercollider/score.neu
cargo run -p neume-cli -- project metadata \
  examples/integrations/supercollider/project.neume-spec.toml \
  --lock examples/integrations/supercollider/project.neume-lock.json
```

## External validation on SuperCollider 3.14.1

Check the installed versions. Both should report `3.14.1`.

```sh
sclang -v
scsynth -v
```

Run the private-server procedure and call
`~neume[\status].value` in the interpreter. After the graph
is installed, the messages should include these lines.

```text
Neume SuperCollider edge observed scsynth boot
Neume SuperCollider graph installed on UDP 57111 with 0.05 second latency
Neume mode start, sclang UDP 9012, scsynth UDP 57111, running true, latency 0.05 seconds
```

Try the five control functions and listen or read the
Neume snapshot. Then stop the synthesis server and listen
again after the replacement graph appears. Repeat with an
external server. In attach mode you'll need to restart that
process yourself and invoke `~neume[\reconnect].value`. In
both workflows, hearing all three voices after restart
tests the installed processes and audio device together.

## Official behavior used by this edge

For how the language process creates and times server
messages, read the architecture, timing, and command
references. For the code used directly by this example,
see the class documentation.
[Server architecture](https://doc.sccode.org/Reference/Server-Architecture.html) ·
[Server timing](https://doc.sccode.org/Guides/ServerTiming.html) ·
[Server commands](https://doc.sccode.org/Reference/Server-Command-Reference.html) ·
[Server](https://doc.sccode.org/Classes/Server.html) ·
[ServerOptions](https://doc.sccode.org/Classes/ServerOptions.html) ·
[SynthDef](https://doc.sccode.org/Classes/SynthDef.html) ·
[Synth](https://doc.sccode.org/Classes/Synth.html) ·
[OSCdef](https://doc.sccode.org/Classes/OSCdef.html)
