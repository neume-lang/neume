# Choose voicings across the cadence

A *voicing* places a chord's notes in particular registers. To make a
drop-2 voicing, start with a close position and lower the second-highest
note an octave. C4, E4, G4, and B4 become G3, C4, E4, and B4. [Berklee's
piano voicing
guide](https://online.berklee.edu/takenote/basic-piano-voicing-techniques/)

Add `keyboard_voicing_plan` to the imports and replace the voice that
played the roots. Keep the same `changes` and give the search a range
of MIDI pitches to work within. `maximum_candidates` bounds the number
of options it can consider per chord.

```neume
bus keys : synth 'fm_epiano'
keyboard = keyboard_voicing_plan(changes, texture=:drop2, low=48, high=88, doubling=:none, maximum_candidates=24)
voice comp on keys = keyboard
```

```sh
neume play examples/book/tonal-jazz-keyboard/02-voice-the-cadence.neu \
  --output cadence-keys.wav --seconds 7
neume inspect source-provenance examples/book/tonal-jazz-keyboard/02-voice-the-cadence.neu \
  --binding keyboard --position 1
```

Compare the `midi_note` assignments at positions 0 and 1. The keyboard
holds MIDI 57, 62, 65, and 72 in both chords, leaving the bass to mark
the change from D to G.

Try raising `low` to `58` in a copy. You should see a different
voicing, since `57` is now outside the range. We've changed which
notes the search can use while keeping the same chord symbols.

[Previous, write three changes](01-chords-and-form.md) ·
[Next, add a walking bass](03-figuration-and-groove.md)
