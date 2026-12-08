# Mark four pulses

Repeat A, B, B-flat, C-sharp in groups of two. The second group begins
at B-flat. A *pointed cycle* designates an origin, A in this example,
and this one also records the two groups.

```neume
use org.neume.structure.cyclic_interlocking exposing [pointed_cycle, source_event]

pointed = pointed_cycle([2, 2], anchor=0, labels=[:anchor, :stressed], pulse_ticks=480)
a = source_event(69, channel=0, duration_ticks=360, phase=0, pulse_ticks=480, velocity=96)
```

The *phase* is the position within a cycle. `a` is at phase zero,
and the other three notes in the file take phases 1 through 3. Since
we've given each pulse 480 ticks, the second group begins at tick 960.
The next cycle begins at tick 1920, where the phase is zero again.

```sh
neume play examples/book/cyclic-interlocking/01-four-pulses.neu \
  --output four-pulses.wav --seconds 3
```

The file plays the four notes as a literal pattern. Count `one two, one
two` against it. Keep that count for the next lesson, when you will hear
fewer attacks in the first cycle.
[Next, place two densities in a form](02-hierarchy-and-density.md)
