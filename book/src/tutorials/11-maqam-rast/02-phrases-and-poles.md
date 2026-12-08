# Put a generator behind the phrase

Keep the plucked part and add a flute shadow. `mode_walk` selects a
succession of degrees from the frame by stepping from one to the next.
Add `@seed 19` to reproduce the same choices in each render.

```neume
{{#include ../../../../examples/book/maqam-rast/lesson-02-seeded-walk.neu:walk}}
```

Raise `shadow.gain` to pick out the walk in the mix, then try
another seed. The walk can change pitches while the plucked phrase
still ends on the tonic. Lower the flute to its original level before
the next lesson, so the plucked phrase is easy to follow.
[MaqamWorld, *Maqam*](https://www.maqamworld.com/en/maqam.php)

```sh
neume play examples/book/maqam-rast/lesson-02-seeded-walk.neu --output /tmp/lesson-02-seeded-walk.wav --seconds 8
```

## Full scores

- [Four-bar authored phrase with a seeded shadow](https://github.com/neume-lang/neume/blob/main/examples/book/maqam-rast/02-directed-walk.neu)

[Write a departure and a return](03-direction-and-sayr.md).
