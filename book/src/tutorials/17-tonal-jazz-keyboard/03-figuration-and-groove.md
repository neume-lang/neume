# Add a walking bass

Give the bass the roots and a pattern for moving between them. A
*figuration cell* provides the rhythm. The walking bass plan fills it
with notes from the current chord and notes that lead to the next.

Import `walking_bass_plan` and give it a range below the existing
keyboard part.

```neume
bus bass : synth 'bass'
walking = walking_bass_plan(changes, low=36, high=57, accent=82, main=74, ghost=60, maximum_candidates=24)
voice walk on bass = walking
```

```sh
neume play examples/book/tonal-jazz-keyboard/03-add-walking-bass.neu \
  --output cadence-with-bass.wav --seconds 7
neume inspect source-provenance examples/book/tonal-jazz-keyboard/03-add-walking-bass.neu \
  --binding walking --position 1 --detail expanded
```

At position 1, the bass starts on MIDI 43 (G). Listen to the first
change with and without `walk`. In the version with bass you can hear
the change of root even though the four keyboard notes are the same.

In the longer study I put some attacks on a triplet grid. If you want
to listen for how swing differs from that grid in actual performances,
Friberg and Sundström compare the timings of performances at different
tempos. [Friberg and Sundström on swing ratios and ensemble timing](https://doi.org/10.1525/mp.2002.19.3.333)

[Previous, choose voicings](02-global-voicing.md) ·
[Next, add a melody and listen](04-render-and-listen.md)
