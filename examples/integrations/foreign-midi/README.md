# Supply a MIDI curve from another application

Export a 128-value curve from a DAW script, a calibration utility, or a
controller. The example host binds that file to
`org.example.controller/lookup.v1`, then prepares the feedback route
for CC 74. Write the array in MIDI input order, from 0 through 127.
Each entry must be an integer from 0 to 127.

For a test curve, generate a response that uses half the knob's input range.

```sh
python3 -c 'import json; print(json.dumps([n // 2 for n in range(128)]))' > /tmp/neume-midi-curve.json
cargo run --locked -p neume-control --example foreign_midi_provider -- /tmp/neume-midi-curve.json
```

The host prints the prepared route values.

```text
CC 74 value   0 ->   0
CC 74 value  40 ->  20
CC 74 value  64 ->  32
CC 74 value 127 ->  63
```

The score compares each entry with its successor during preparation.
Generate `[127 - n for n in range(128)]` and try again. The
`calibration.monotone` law reports input 0, where 127 would fall to 126.
Keep the JSON file with the score to reproduce the table. Run the host
again to prepare a changed curve.

To hear a foreign handler with a hardware controller or another application,
open the bundled [foreign delay score](../../small/effects/foreign_delay.neu)
in the stock CLI or TUI. Set `input knobs` to the controller's port or to a
virtual MIDI port carrying output from a DAW or Max. Send CC 74 for feedback
and CC 71 for mix. This score uses the bundled range provider, which is
already attached in the standard app. The custom host command above
prepares and inspects the route.

[Runtime providers and host interfaces](../../../book/src/reference/integration-contracts.md#runtime-providers) · [Rehearse effect handlers with a MIDI knob](../../../book/src/how-to/rehearse-effect-handlers.md)
