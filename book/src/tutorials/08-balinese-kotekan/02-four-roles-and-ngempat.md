# Distribute the same figure across four roles

Use `kotekan_empat` to give four players two attacks apiece. Add the two
destination instruments from the example file and replace the original
voices with these four.

```neume
{{#include ../../../../examples/book/balinese/lesson-02-four-parts.neu:roles}}
```

Mute `third_part` and listen for the two gaps. Then restore it and pick
out its notes in the full figure. The assignment uses slot positions.
Christiana and Adi discuss how *ngempat* uses pitch and follows the
core melody.
[Christiana and Adi, *Garap Kotekan Gamelan Bali*](https://jurnal.isbi.ac.id/index.php/Prosiding/article/download/3167/1787)

```sh
neume play examples/book/balinese/lesson-02-four-parts.neu --output /tmp/lesson-02-four-parts.wav --seconds 3
```

## Full scores

- [Four Threads, One Flower](https://github.com/neume-lang/neume/blob/main/examples/book/balinese/02-four-role-partition.neu)

[Put a slower line under those attacks](03-core-melody-and-limits.md).
