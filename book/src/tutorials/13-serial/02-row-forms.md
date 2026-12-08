# Change a series one position at a time

To invert a pitch class, subtract it from a constant and reduce the
result modulo twelve. Use `a = 3` here. The first two classes become `3
- 0 = 3` and `3 - 1 = 2`. Add `series_invert` to the `exposing` list and
write the new binding.

```neume
inverted = source |> series_invert(parameter=3)
```

We get `[3, 2, 11, 9]`. You can check the third class by adding twelve to
`3 - 4`. The `11` stays in the third position. A *retrograde* reverses the
positions, bringing the original final `6` to the beginning.

Add `series_retrograde` and `series_multiply` to the import.

```neume
backward = source |> series_retrograde()
times_five = source |> series_multiply(parameter=5)
```

Multiplication is like inversion in that we compute the result at each
position. Here we multiply by five and reduce modulo twelve. Why five?
It has an inverse modulo twelve, so distinct classes stay distinct.
Try applying the same arithmetic with two. The classes `0` and `6`
would both map to `0`, which is why the operation rejects that
parameter.

Keep `inverted` for the experiment where we play it and the source with
the same rhythm. First, let's see what the interval counts tell us about
a different set. [Compare two interval inventories](03-partitions-and-relations.md)
