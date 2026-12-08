# Hear the punctuation of a larger cycle

Start with the punctuation alone. In this 32-pulse cycle, each pulse is
a quarter note and the gong returns after eight bars. Leave out the
`low_outline` voice in the downloaded score to hear where the other
strokes fall between gong strokes.

```neume
{{#include ../../../../examples/book/javanese/lesson-01-gongan.neu:cycle}}
```

For the part we'll add, choose the five-pitch sléndro teaching
table. Put the directive with the tempo and bar count.

```neume
{{#include ../../../../examples/book/javanese/lesson-01-gongan.neu:tuning}}
```

In the first note below, `43` selects a MIDI key number. The
table gives that number a pitch, so it can sound at a different
frequency from MIDI 43 on an ordinary piano. I'll use a low
note on the first beat of every bar to make the eight bars
easy to count.

```neume
{{#include ../../../../examples/book/javanese/lesson-01-gongan.neu:outline}}
```

Count bars using the low notes and listen for the gong that closes the
cycle. The intervening punctuation tells you where you are in the
eight-bar span. The longer example draws its sléndro sanga
material from the documented context described in its source.

```sh
neume play examples/book/javanese/lesson-01-gongan.neu --output /tmp/lesson-01-gongan.wav --seconds 27
```

## Full scores

- [At the Gongan Boundary](https://github.com/neume-lang/neume/blob/main/examples/book/javanese/01-colotomic-cycle.neu)

[Fit more notes in the same amount of time](02-density-within-the-cycle.md).
