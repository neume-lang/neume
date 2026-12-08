# Keep the return audible in an arrangement

Set `@bars 8` and apply `repeat(2)` to the four-bar melody. Add the
named maqsum pattern with `punctuation`, the same constructor used for
the teental exercise.

```neume
{{#include ../../../../examples/book/maqam-rast/lesson-04-arrange.neu:drum}}
```

Name both four-bar sections, then follow the plucked line down to `^1`
twice. If the drums cover the tonic, mute them and bring their gain up
until you can hear both parts. In the longer example, the answer uses a
breathier sound before the plucked line returns.

```sh
neume play examples/book/maqam-rast/lesson-04-arrange.neu --output /tmp/lesson-04-arrange.wav --seconds 27
```

## Full scores

- [Eight-bar Rast electronic study](https://github.com/neume-lang/neume/blob/main/examples/book/maqam-rast/04-complete-study.neu)

[Work with pitch classes and their order](../13-serial/index.md).
