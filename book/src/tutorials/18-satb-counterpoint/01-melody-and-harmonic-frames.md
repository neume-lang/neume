# Write two harmonic frames

Give the soprano C5 and D5. Put C major under the first note and G7
under the second. A *harmonic frame* lists the pitch classes available
at each position. The assignment to voices can come later.

```neume
use org.neume.traditions.counterpoint exposing [frame]

frames = [frame([0, 4, 7]), frame([2, 5, 7, 11])]
voice soprano on lead = "72 74"
```

At the first position, `0`, `4`, and `7` stand for C, E, and G. Read
the second frame the same way and you get D, F, G, and B, the classes
we want for G7. The soprano starts on MIDI `72` (C5). In the frame,
`0` includes C in any octave.

```sh
neume play examples/book/satb-counterpoint/01-two-harmonic-frames.neu \
  --output canticle-soprano.wav --seconds 4
```

You'll hear the soprano rise by a whole step, with no voices under it
yet. On the next page we'll write a bass that moves the other way.
[Next, add a bass and anchor both lines](02-anchors-and-rules.md)
