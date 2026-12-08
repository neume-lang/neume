# Make the transition together

Begin with both parts at the same density. As the tempo falls, let the
upper part fit more notes into each bar. A *transition profile* sets the
timing of the changes for all the parts.

```neume
{{#include ../../../../examples/book/javanese/lesson-03-transition.neu:boundary}}
```

The punctuation takes the `:boundary` role, which gives it an
accent change. The upper line takes `:elaboration`, which
changes its density. The profile now sets the density that `laya` set
directly before. A new part has a written phrase, and the
`:melodic_direction` role brings it in during the transition.

```neume
{{#include ../../../../examples/book/javanese/lesson-03-transition.neu:elaboration}}
```

Finally, the cue part plays in the last slot of the third bar
and at the start of the fourth and sixth bars (counting from
1). Listen to just that part once if you have trouble picking
out the cue under the full texture.

```neume
{{#include ../../../../examples/book/javanese/lesson-03-transition.neu:cue}}
```

Now listen around the first cue. You'll hear the answering
part enter in the fourth bar. The upper line goes through
ratios of 3/2 and 2/1 as the tempo moves from 92 toward 69
BPM. The same profile coordinates both changes. Sumarsam describes
how the players bring about changes in *irama* in an ensemble.
[Sumarsam, *Temporal and Density Flow*](https://sumarsam.faculty.wesleyan.edu/files/2023/01/4_Temporal_and_Density_Flow.pdf)

```sh
neume play examples/book/javanese/lesson-03-transition.neu --output /tmp/lesson-03-transition.wav --seconds 28
```

## Full scores

- [Returning Light](https://github.com/neume-lang/neume/blob/main/examples/book/javanese/03-cycle-and-tempo-study.neu)

[Use a faster figure to make complementary parts](../08-balinese-kotekan/index.md).
