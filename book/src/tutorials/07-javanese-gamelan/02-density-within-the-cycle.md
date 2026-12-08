# Keep the cycle and double the density

Use `laya` to play the notes of each bar twice in the time of one bar.
The upper part doubles its *density*, or the number of notes it plays in
that span.

```neume
{{#include ../../../../examples/book/javanese/lesson-02-density.neu:density}}
```

The upper line is five MIDI key numbers higher. Compare the two
densities by removing `laya` and keeping `transpose(5)`. Count to the
next gong stroke in both versions. Each cycle still takes eight bars.

We'll use this relation between density and span in the next
lesson. For what else changes with *irama*, look at Sumarsam's
account of the players' technique and how they respond to one
another.
[Sumarsam, *Temporal and Density Flow*](https://sumarsam.faculty.wesleyan.edu/files/2023/01/4_Temporal_and_Density_Flow.pdf)

```sh
neume play examples/book/javanese/lesson-02-density.neu --output /tmp/lesson-02-density.wav --seconds 27
```

## Full scores

- [Lanterns Across a Fixed Cycle](https://github.com/neume-lang/neume/blob/main/examples/book/javanese/02-fixed-cycle-density.neu)

[Give the players a shared transition](03-tempo-density-and-irama.md).
