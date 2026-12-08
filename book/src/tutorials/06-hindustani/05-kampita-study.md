# Place oscillation inside a phrase

Compare a steady Ga with one that oscillates for the same duration.
Apply `ornament` to the melody from the previous lesson.

```neume
{{#include ../../../../examples/book/hindustani/lesson-05-oscillation.neu:ornament}}
```

The registered `:kampita` model produces pitch bends. Render
once as written and once with only the ornament removed.
Ga in the opening and Sa at the beginning of the answer give
you time to hear the pitch move more than once. Then vary
`rate` while holding `depth` fixed. This changes how often
the bend recurs while the same note occupies the same slot.

Ratanjankar discusses how musicians use gamaka terminology. McIntosh
follows the role of melodic motion in defining a tone in khayal.
[Ratanjankar, *Gamakas in Hindusthani Music*](https://musicacademymadras.in/catalogue/files/journals/Vol.31_1960.PDF.pdf) ·
[McIntosh, doctoral research](https://openaccess.city.ac.uk/id/eprint/8265/)

```sh
neume play examples/book/hindustani/lesson-05-oscillation.neu --output /tmp/lesson-05-oscillation.wav --seconds 24
```

## Full scores

- [Oscillation study with drone](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/05-kampita-study.neu)

[Build a Rast phrase around two points of emphasis](../11-maqam-rast/index.md).
