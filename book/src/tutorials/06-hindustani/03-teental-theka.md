# Give the phrase a place in teental

Count to sixteen in groups of four. Clap on 1, 5, and 13 and wave on 9.
The counts of teental are *matras*. The return at 1 is *sam*, and the
third group opens with *khali*. [Bauer, UCI Hindustani music
outline](https://music.arts.uci.edu/abauer/148_2018/readings/Outline_Hindustani_music.pdf) ·
[Bakan, Hindustani music
chapter](https://music.arts.uci.edu/abauer/148_2018/readings/Bakan-world-music-traditions-transformations-Hindustani.pdf)

```neume
{{#include ../../../../examples/book/hindustani/lesson-03-teental.neu:theka}}
```

A *theka* is a recurring pattern of strokes for a cycle.
We'll use the registered one for teental and repeat the two
melodic bars to fill all sixteen counts. The example also
sets `@bars 4` and gives the drone four bars.

Clap and wave through the percussion alone. Listen for the stroke at 9
as you wave. Restore the melody and find count 1 again by following the
drums through the motif's opening rest.

```sh
neume play examples/book/hindustani/lesson-03-teental.neu --output /tmp/lesson-03-teental.wav --seconds 13
```

## Full scores

- [A plucked cyclical melody over the theka](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/03-teental-theka.neu)

[Give the next sam a new phrase](04-yaman-in-teental.md).
