# Put a pickup against the cycle

Add a bass pickup before the end of each of four bars. `pattern` takes
one mini-notation string per bar, so each pickup can have its own pitch.

```neume
{{#include ../../../../examples/book/son-clave/lesson-02-bass-pickup.neu:parts}}
```

Listen for F in the next-to-last slot of the first bar.
To hear what a one-slot delay does, exchange `f2` with the rest
after it. The bass now plays near the end of the bar and the
five clave attacks stay put. If you can't hear the shift, export
each version with `neume export` and `-f midi` and compare where
the first bass note starts in a piano roll.

```sh
neume play examples/book/son-clave/lesson-02-bass-pickup.neu --output /tmp/lesson-02-bass-pickup.wav --seconds 11
```

[Hear where the second side begins](03-mark-orientation.md).
