# Mark both sides of the clave

Add a quiet click at the start of each side. Since `hits` counts from 1
and each half takes eight of sixteen steps, set the clicks at steps 1
and 9.

```neume
{{#include ../../../../examples/book/son-clave/lesson-03-side-markers.neu:markers}}
```

Listen to the clicks against the bass pickup, then swap the clave to
2-3. Count the same eight steps between clicks and listen for the
strokes to change sides.

```sh
neume play examples/book/son-clave/lesson-03-side-markers.neu --output /tmp/lesson-03-side-markers.wav --seconds 11
```

## Full scores

- [Four-cycle ensemble with side markers](https://github.com/neume-lang/neume/blob/main/examples/book/son-clave/03-orientation-landmarks.neu)

[Use the groove to set up an exchange between two parts](04-inspect-the-onset-cell.md).
