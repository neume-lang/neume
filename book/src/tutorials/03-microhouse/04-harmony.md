# 4. Voice four chords

D minor seventh gives the keyboardist D, F, A, and C. A *voicing* places
the notes in specific octaves. Give Neume the chord symbol and a voicing
plan, then change the chord symbols to hear the pad follow a
progression.

## Add one chord

We'll take two operations from the Western tonal package. Put the
`use` declaration below `@bpm`, the instrument and chord definitions
above the voices, and the pad voice at the end.

```neume
use org.neume.tonal.western as tonal exposing [chord_symbol, keyboard_voicing_plan]

instrument keys = synth :warm_pad

d_minor = chord_symbol('Dm7')
pad_plan = keyboard_voicing_plan([d_minor], texture=:drop2)

voice pad on keys = pad_plan
```

`d_minor` is the chord value and `pad_plan` is the voicing request.
A *drop-2 voicing* lowers the second-highest note of a close voicing by
an octave. Pass the chords as a list, even for a single chord. The pad
stops after the first bar.

```console
neume play microhouse.neu --output one-chord.wav --seconds 8
```

## Ask for four bars of harmony

Give the pad a chord for each bar. Keep `d_minor` and replace the
`pad_plan` line with the block below.

```neume
c_major_nine = chord_symbol('Cmaj9')
g_major = chord_symbol('G')
changes = [d_minor, c_major_nine, g_major, d_minor]
pad_plan = keyboard_voicing_plan(changes, texture=:drop2)
```

I'm moving from Dm7 to Cmaj9 to G before going back to Dm7. Listen
for the B natural in G against the D in the bass. It's the major
sixth above D, the interval I'm after in this D Dorian example.

```console
neume play microhouse.neu --output four-chords.wav --seconds 8
neume inspect source-provenance microhouse.neu --binding pad_plan
```

Selecting playable notes from a chord sequence is called *realization*.
The second command shows the notes Neume chose for `pad_plan`. To move
the pad higher, adjust the `low` and `high` register bounds.

[Harmony checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-04-harmony.neu) ·
[Next, take the drums out](05-arrangement.md) ·
[Package activation](../../reference/package-activation.md)
