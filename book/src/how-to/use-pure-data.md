# Use Neume with Pure Data vanilla

The four-bar example sends each Neume note's velocity to a gate in Pure
Data. The patch can also start and stop Neume. It uses objects included
with Pd vanilla `0.56-5`.

## Before you start

From a Neume checkout, make sure you have `pd` and an audio profile for
Neume's built-in synth. If you need the persistent output ID for the profile,
run `neume play --list-devices --json`. Pd uses the output selected in its
own audio settings. [Audio profiles](../reference/audio-profiles.md)

## Read the score

A bus gives the outgoing events an address. Here `pd_events` sends to port
`9011` on the same machine, and `pd_pulse` plays three notes per bar through
it. `neume_voice`, in the same score, plays through a built-in synth.

```neume
bus pd_events @ host='127.0.0.1', port=9011 : osc '/neume/events/pulse'
let pulse = "c3 ~ c3 [~ c3]" |> repeat(4)
voice pd_pulse on pd_events = pulse
```

A note-on sends the normalized velocity and a note-off sends `0.0`. The
oscillator in Pd supplies the pitch.
[Example score](https://github.com/neume-lang/neume/blob/main/examples/integrations/pure-data/score.neu)

## Open the Pd patch

```console
pd examples/integrations/pure-data/neume-vanilla.pd
```

Turn on DSP in Pd. The patch listens for events on UDP `9011`. On load, it
also points its outgoing control messages at UDP `9000`, where we'll give
Neume its input. The synthesis ends in `dac~`. You can follow that signal
back to the oscillator if you want to see where Pd sets the pitch.

<a id="start-the-checked-neume-edge"></a>
## Start Neume

In another terminal, launch the example with your profile.

```console
cargo run --release -p neume-live --example pure_data_edge -- PROFILE.toml
```

Before playback starts, the example checks that the event address and the
controls in `mapping.json` agree with the score. On success it prints the
Neume control input at `127.0.0.1:9000`, the Pd event address, and the
OSCQuery URL at `http://127.0.0.1:5678/`. If it reports a missing endpoint,
compare the mapping with the name of the synth or track in the score.

## Play and change the sound

The Pd event lamp should blink, and the velocity box should return to zero
between pulses. You should hear a 220 Hz tone from Pd and a separate part
from Neume. If the lamp blinks and Pd is silent, check its DSP and audio
output settings. If it stays dark, check the event port.

Try `stop`, then `play` in the patch. Next, change the BPM to 108 and listen
for the change on both sides. The patch accepts BPM from `30` to `300`. The
cutoff control changes the Neume voice in Hz (`20` to `20000`), and pan moves
that voice from left (`-1`) to right (`1`).

## Inspect the live namespace

An *OSCQuery* response describes the available OSC controls. Use it to check
an endpoint's address, access, type, and range. The response describes the
same revision of endpoints that Neume accepts over UDP.

```console
curl 'http://127.0.0.1:5678/?HOST_INFO'
curl 'http://127.0.0.1:5678/transport/play'
curl 'http://127.0.0.1:5678/transport/bpm'
curl 'http://127.0.0.1:5678/synths/neume_voice/cutoff'
curl 'http://127.0.0.1:5678/tracks/neume_voice/pan'
```

The Pd patch uses the literal addresses in `mapping.json` so it can work with
the vanilla objects. Use the exact address from the response when adding a
control. Neume percent-encodes owner names when they require it.
[OSC control input](../reference/osc-control-input.md)

## Restart one side

Close and reopen the Pd patch to listen again on `9011`. Its sender will
point at `9000` on load. To restart Neume, press Enter in its terminal and
run the same command again. Each side returns to the same ports, and the
patch's event lamp should blink again when Neume plays.

The `connected` toggle tells you about Pd's local `netsend` state. Check the
lamp for incoming events and `HOST_INFO` for Neume's discovery service.

## Know what this event mapping loses

If you change `c3` to `c4` in the Neume pulse, Pd still plays 220 Hz.
The gate carries velocity, while the oscillator fixes the pitch. The
event message also leaves out tuning, pitch bend, MPE, and the original
beat or bundle timetag. The vanilla patch sends immediate control messages.
If you need scheduled control in a different client, Neume also accepts
incoming OSC bundles. OSCQuery reports metadata, so after reopening the Pd
patch you'll read its local knob values until you change them.

## Verify the integration

```console
cargo test -p neume-live --test pure_data_reference
cargo check -p neume-live --example pure_data_edge
cargo run -p neume-cli -- check examples/integrations/pure-data/score.neu
```

The tests check the score, patch, addresses, packet shape, and endpoint
metadata without opening an audio device. For the audible check, use the
lamp and stop/play steps above on the two outputs you plan to use.
[Integration files and verification](https://github.com/neume-lang/neume/blob/main/examples/integrations/pure-data/README.md)
