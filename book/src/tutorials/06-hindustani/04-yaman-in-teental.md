# Turn the motif into a measured refrain

The first phrase rests on *sam* and starts below middle Sa. To give the
answer a different entrance, put Sa on *sam* and listen for it with the
opening stroke of the theka.

```neume
{{#include ../../../../examples/book/hindustani/lesson-04-refrain.neu:refrain}}
```

Use `@bars 8`, give the theka two cycles, and keep the
drone going for eight bars. You can name the two ranges as
sections so it's easy to find the answer in the source.

At the beginning of the second cycle you should hear the
drum stroke and `^8` together. Try replacing that first
`^8@2` with `~@2`, which leaves room for the drum stroke on
its own and keeps the later notes in place. (The replacement
has the same weight.) Restore the Sa to hear what the two
attacks do together.

```sh
neume play examples/book/hindustani/lesson-04-refrain.neu --output /tmp/lesson-04-refrain.wav --seconds 24
```

## Full scores

- [Eight-bar Yaman gat sketch](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/04-yaman-in-teental.neu)

[Hear what happens when the held note itself moves](05-kampita-study.md).
