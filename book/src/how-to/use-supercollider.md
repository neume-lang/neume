# Use Neume with SuperCollider

Neume schedules the score and sends velocity and gate messages to
SuperCollider. The `sclang` adapter forwards them to three nodes in
`scsynth`. To test the connection in the other direction, change the cutoff
or pan of Neume's own synth from the interpreter.

## Before you start

Use a Neume checkout, a strict audio profile for its built-in synth, and the
SuperCollider `3.14.1` release. Check that both programs come from that
release.

```console
sclang -v
scsynth -v
```

If you need to write Neume's profile, get the catalog with `neume play
--list-devices --json` first. [Audio profiles](../reference/audio-profiles.md) ·
[SuperCollider release pin and setup](https://github.com/neume-lang/neume/blob/main/examples/integrations/supercollider/README.md)

<a id="read-the-complete-score"></a>
## Follow the bass part

The address `/neume/sc/bass` selects the bass node. Bell and air use
separate addresses on the same UDP port. The built-in synth plays
`neume_voice` and accepts the cutoff and pan messages below.

```neume
bus sc_bass_events @ host='127.0.0.1', port=9012 : osc '/neume/sc/bass'
let bass_line = "c3 ~ c3 c3" |> repeat(8)
voice sc_bass on sc_bass_events = bass_line
```

The event supplies a velocity or closes the gate. The adapter sets the
bass node to a fixed frequency for the repeated `c3`.
[Example score](https://github.com/neume-lang/neume/blob/main/examples/integrations/supercollider/score.neu)

## Verify the checked project before opening audio

```console
cargo run -p neume-cli -- project metadata \
  examples/integrations/supercollider/project.neume-spec.toml \
  --lock examples/integrations/supercollider/project.neume-lock.json
```

The lock covers the score and the `adapter` directory. If you change the
score or the adapter, the example requests a matching lock before starting.
[Project specifications and locks](../reference/project-format.md)

## Start Neume

From the checkout, pass the strict profile for your machine.

```console
cargo run --release -p neume-cli --example supercollider_edge -- PROFILE.toml
```

On success it prints the OSC control input on UDP `9000` and its OSCQuery
URL on HTTP `5679`. The host verifies both sides of the routing before it
opens audio. If you get an address error, check which process owns the port.

## Start SuperCollider and its private server

In another terminal, start the language adapter.

```console
sclang examples/integrations/supercollider/adapter/neume-supercollider.scd start
```

The adapter listens for gates on UDP `9012` and starts a private `scsynth`
on loopback UDP `57111`. It installs its `SynthDef`s, group `2000`, and nodes
`2101`, `2102`, and `2103`. If you want a particular output device for that
server, set `NEUME_SC_OUTPUT_DEVICE` before starting `sclang`.

You should hear three SuperCollider layers and Neume's built-in voice. The
programs open their outputs separately. If you hear only Neume, read the
server boot messages in `sclang` and check the output device for `scsynth`.

## Change Neume from the SuperCollider interpreter

Try these expressions one at a time so you can hear what each changes.

```supercollider
~neume[\stop].value;
~neume[\play].value;
~neume[\bpm].value(108);
~neume[\cutoff].value(2400);
~neume[\pan].value(-0.35);
```

Stop and play change the transport. BPM changes the timing of all four
voices. Cutoff and pan affect only Neume's `neume_voice`. The expressions
send these exact addresses.

| Expression | Neume OSC address |
| --- | --- |
| `~neume[\stop].value` | `/transport/stop` |
| `~neume[\play].value` | `/transport/play` |
| `~neume[\bpm].value(108)` | `/transport/bpm` |
| `~neume[\cutoff].value(2400)` | `/synths/neume_voice/cutoff` |
| `~neume[\pan].value(-0.35)` | `/tracks/neume_voice/pan` |

## Inspect the live namespace

You can read the OSC type, read or write access, range, and unit from
OSCQuery. Use the response if you're adding a control and need to know what
argument to send. `HOST_INFO` describes the host itself.

```console
curl 'http://127.0.0.1:5679/?HOST_INFO'
curl 'http://127.0.0.1:5679/transport/bpm'
curl 'http://127.0.0.1:5679/synths/neume_voice/cutoff'
curl 'http://127.0.0.1:5679/tracks/neume_voice/pan'
```

## Attach instead of owning the server

If you already manage `scsynth` yourself, run it on the expected address
and then start the adapter in `attach` mode. The same nodes and score
mapping are used. You'll manage when the server starts and stops.

```console
scsynth -u 57111 -B 127.0.0.1 -i 0 -o 2 -z 64 -l 1
```

```console
sclang examples/integrations/supercollider/adapter/neume-supercollider.scd attach
```

## Observe latency and health

Run `~neume[\status].value` in `sclang` to check the adapter. Each forwarded
gate uses a 50 ms `Server.sendBundle` latency and the server uses 64-frame
blocks. The 50 ms is a scheduling setting. A physical round-trip estimate
needs a measurement at the audio inputs and outputs.

If a private server exits, the adapter reports the loss, reconnects, and
reinstalls its nodes. In `attach` mode it reports the loss and lets you
restart the server. After you restart it, run `~neume[\reconnect].value`.

## Stop cleanly

Call `~neume[\shutdown].value` to free the adapter's `OSCdef` objects and
nodes. In `start` mode it also quits the private server. In the Neume
terminal you can type `status` to see transport, peak, and OSC write
counters. Press Enter on an empty line to stop the host.

## Understand the mapping limits

A positive velocity opens the gate and scales the node's gain. Zero closes
it. The node uses its configured frequency, so even if a score sends a pitch
change, the synth still sounds the assigned frequency. The same applies to
cents, pitch bend, and MPE. The messages carry neither the source beat nor a
source timetag. The adapter schedules its own bundles. OSCQuery describes
the controls, and the interpreter's stored values are local to its session.

## Run repository validation

```console
cargo test -p neume-cli --test supercollider_reference
cargo check -p neume-cli --example supercollider_edge
cargo run -p neume-cli -- check examples/integrations/supercollider/score.neu
```

The tests check the reference files, routes, packet shape, and endpoint
metadata without starting audio. Use the supervised smoke to check your
SuperCollider binaries and recovery in both server modes. On the setup you
want to play through, also listen for all four voices and try the five
controls above. [Supervised smoke and mapping tables](https://github.com/neume-lang/neume/blob/main/examples/integrations/supercollider/README.md)
