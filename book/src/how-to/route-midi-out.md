# Route events to external MIDI

A MIDI bus sends a Neume voice's notes to an instrument on a MIDI port.
Use a virtual port to play a synth in another application on the same
computer.

## List available output ports

```console
neume midi list-outputs
```

Pick the port that the receiving application is listening to. Neume takes
the first case-insensitive substring match, so give it the whole name if two
ports have similar names.

## On macOS

In Audio MIDI Setup, open **MIDI Studio**, double-click **IAC Driver**, and
put the device online. Add a bus if you don't have one. Run `neume midi
list-outputs` again and copy the name of the new port. Then select that port
as the MIDI input in the receiving application.

```neume
bus ext_synth : midi 'IAC Driver Bus 1'
voice lead on ext_synth = "c4 e4 g4 c5"
```

Play the score. The receiving application's MIDI monitor should show four
note-on messages and their corresponding note-offs. If it shows activity and
you hear nothing, check the receiving track's input channel and whether that
track is set to play incoming notes.

## Adding a runtime port

You can add an output for one run using `--midi`. Repeat the option if you
need several destinations.

```console
neume play piece.neu --audio-profile studio.toml --midi 'IAC Driver Bus 1'
```

## Channel and velocity

If the receiving instrument listens on channel 5, set `ch=5` on its bus. A
bus can also supply a velocity for notes whose patterns leave it unspecified.

```neume
bus ext @ ch=5, vel=80 : midi 'IAC Driver Bus 1'
```

[Bus target reference](../reference/bus-targets.md#midi) ·
[Receive MIDI in Neume](route-midi-in.md)
