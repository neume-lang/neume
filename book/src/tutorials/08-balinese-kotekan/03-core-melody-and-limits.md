# Put the interlock around a core

Write a second bar with an empty last slot. Alternate the two bars to
get four, then pass the new `interlock` to each of the four voices.

```neume
{{#include ../../../../examples/book/balinese/lesson-03-core.neu:form}}
```

Set a few low attacks against the interlock. Let MIDI key 50 sound on
its own in the last bar of the core part.

```neume
{{#include ../../../../examples/book/balinese/lesson-03-core.neu:core}}
```

Listen to the core first and follow its return to 50. Then
bring the interlock back and try to follow the same note.
If the low line disappears for you, lower the gain on the
faster parts and hear where you can pick it out again.
In *River Flash*, two faster parts vary their dynamics and a separate
voice marks the cycle. Bakan describes how the relation to the core is taught
and played within an ensemble.
[Bakan, *Lessons from a World*](https://music.arts.uci.edu/abauer/148_2018/readings/Bakan-Lessons-From-A-World.pdf)

```sh
neume play examples/book/balinese/lesson-03-core.neu --output /tmp/lesson-03-core.wav --seconds 8
```

## Full scores

- [River Flash](https://github.com/neume-lang/neume/blob/main/examples/book/balinese/03-core-and-interlock.neu)

[Next, hear a pitch change within a held note](../19-continuous-pitch/index.md).
To pick notes by degree instead of key number, see
[the opening Yaman phrase](../06-hindustani/index.md).
