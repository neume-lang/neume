# Shape a Yaman motif

Write Ni, Re, and Ga as degrees of Yaman. A degree is a position in the
active pitch frame. For instance, `^7` selects position seven. The root,
frame, and tuning determine which pitch sounds.

```neume
{{#include ../../../../examples/book/hindustani/lesson-01-motif.neu:frame}}
```

Take `^8` as middle Sa. Use `^7` for Ni below Sa and `^9` and `^10` for
Re and Ga above it. The `sruti_22` table fixes the pitches for this
example.

```neume
{{#include ../../../../examples/book/hindustani/lesson-01-motif.neu:phrase}}
```

Listen for the last tone each time the figure comes around.
That's Ga. If you replace the initial rest with `^10`, you'll
also hear Ga *before* the approach begins. Do you hear that as
part of the approach, or as the end of the preceding phrase?
Keep the rest in your working copy for the next example.
[Darbar, *Yaman*](https://darbar.org/raga/yaman/)

```sh
neume play examples/book/hindustani/lesson-01-motif.neu --output /tmp/lesson-01-motif.wav --seconds 10
```

## Full scores

- [Yaman motif with a drone and four-bar contour](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/01-yaman-frame.neu)

[Give the arrival more of the bar](02-alap-space.md).
