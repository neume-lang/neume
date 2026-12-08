# Put space around the phrase

In the four equal slots from the last lesson, each note takes the same
time. Put Re and Ga inside one bracketed slot to reach Ga sooner. Then
give the following Ga twice the weight of an ordinary slot with `@2`.

```neume
{{#include ../../../../examples/book/hindustani/lesson-02-space.neu:space}}
```

Add a quiet drone so we have the same pitches in the
background during both versions.

```neume
{{#include ../../../../examples/book/hindustani/lesson-02-space.neu:drone}}
```

Compare where Ga first sounds in the two bars. In the second
bar we get to it within the bracketed group and hear it again
on the longer note. In the longer opening I've used this way
of redistributing time to suggest something of the
spaciousness of alap, still working within a fixed grid.

```sh
neume play examples/book/hindustani/lesson-02-space.neu --output /tmp/lesson-02-space.wav --seconds 12
```

## Full scores

- [Six-bar spacious opening](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/02-alap-space.neu)

[Hear the same approach against a recurring stroke pattern](03-teental-theka.md).
