# Distinguish order from membership

A *pitch class* groups pitches an octave apart. Number the classes from
C as `0`, counting up in semitones. E is `4` in any octave. Store the
same four pitch classes twice in `series.neu`.

```neume
use org.neume.theory.pitch_class_set_serial exposing [ordered_series, pitch_class_set, interval_class_vector]

source = ordered_series([0, 1, 4, 6])
members = pitch_class_set([0, 1, 4, 6])
```

Appending a second `0` would give the series five positions, but the set
would still have four members. Keep the original four entries and count
the intervals between members.

```neume
intervals = interval_class_vector(members)
```

To make the *interval-class vector*, we take each unordered pair and
measure the shorter distance around the twelve classes. For instance,
go from C to F sharp and you get six semitones either way. Go from E to
F sharp and the shorter distance is two. If you list all six pairs,
you'll get each distance from one to six exactly once.

Use `neume check series.neu` to check the bindings. On the next page we'll
use `source` so we can see what happens to each particular position.
[Change a series one position at a time](02-row-forms.md)
