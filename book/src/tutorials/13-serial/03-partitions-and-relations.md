# Compare two interval inventories

Swap `4, 6` for `3, 7` to get a different set with the same interval
counts. Check by measuring the six pairs in `[0, 1, 3, 7]`, as you did
for `[0, 1, 4, 6]`.

Add `set_class_relations` to the import and compare the sets.

```neume
other = pitch_class_set([0, 1, 3, 7])
relation = set_class_relations(members, other=other)
```

We call the sets *Z-related* because they share an interval-class vector
and neither transposition nor inversion carries one to the other. If you
play the classes in the order written, the first step is a semitone in
both, though the second is three semitones in the original and two in
`other`. The vector counts pairs regardless of how we order the notes.

A *partition* of lengths `[2, 2]` puts the break in `source` between `1`
and `4`. With `[1, 3]`, the break would fall after `0`. Keep `[2, 2]`
for the played phrase.
[Give the series a register and rhythm](04-compose-and-verify.md)
