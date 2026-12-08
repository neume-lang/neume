# Map a rhythm onto a tuning

Start with an eight-pulse bar and place the lead on four of those
pulses. The reply uses the same placement a pulse later. The degree
families use the supplied Rast frame and 24-EDO tuning.

```neume
{{#include ../../../examples/small/structure/indexed_tuning.neu}}
```

`Pulse` names eight subdivisions of a bar. `rhythm_map` sends
four of them to note choices and the other four to `:gap`.
Both degree families give `:gap` the value zero, so the same
pulse positions can carry a rest in either part.

The lead uses degrees 1, 3, and 5. `tabulate` visits each note choice
for the reply. It changes the color and fifth choices to degrees 4
and 8, and reads the home and gap entries from the lead. `late` looks
up the previous pulse, including the last pulse at the start of the
bar. `compose_maps(late, rhythm_map)` follows that pulse back to its
note choice before the reply reads a degree.

Change the `4` in `reply_degree` to `3` to match the lead's color
while retaining the delay. To move an onset in both voices, swap the
`:fifth` and `:gap` images at the fifth and sixth pulses of
`rhythm_map`. Both moves keep the same number of attacks.

```console
neume check --types examples/small/structure/indexed_tuning.neu
neume play examples/small/structure/indexed_tuning.neu --output rast-grid.wav --seconds 10
```

[Finite axes, maps, and families](../reference/finite-axes.md) ·
[Edit and launch a track in the TUI](../tutorials/05-tui-tour.md)

## Use a different type for each slot

In this call and reply, the material table holds two patterns and a
repeat count. Each slot gets its own type through `FamilyBy`.

```neume
{{#include ../../../examples/small/structure/indexed_form.neu}}
```

The map puts the call in `:opening`, the answer in `:turn`, and
the count in `:copies`. After `reindex`, lookups of the opening and
turn still give patterns, and `form[ScoreSlot.copies]` still gives
an integer. Change the `2` to `3` in `material` to repeat the
call for one more bar before the answer.

```console
neume check --types examples/small/structure/indexed_form.neu
neume play examples/small/structure/indexed_form.neu --no-loop --output indexed-form.wav --seconds 10
```
