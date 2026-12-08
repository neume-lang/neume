# Hear cycle, grouping, and phrase

Count `1 2 | 1 2 | 1 2 | 1 2 3` and then `1 2 3 | 1 2 | 1 2 | 1 2`.
There are nine eighth notes in each bar. In the first bar the extra
eighth extends the last group, and in the second it extends the first.
Meter gives the bar length, while the group lengths tell you where to
tap within it.

```neume
{{#include ../../../../examples/book/ottoman-aksak/lesson-01-cycle.neu:cycle}}
```

`@cycle :aksak_9_8` supplies the meter and the group lengths.
`punctuation(:usul_aksak_9_8)` puts down the kit strokes, as the
clave specification did in the last example. Count all nine
units once through the recording. The fourth group begins
at 7. Count it once more and listen for the strokes that
fall between group starts. We'll write those out next.

```sh
neume play examples/book/ottoman-aksak/lesson-01-cycle.neu --output /tmp/lesson-01-cycle.wav --seconds 14
```

## Full scores

- [Rast phrase with the Aksak scaffold](https://github.com/neume-lang/neume/blob/main/examples/book/ottoman-aksak/01-aksak-punctuation.neu)

[Articulate six darb starts](02-use-the-punctuation.md).
