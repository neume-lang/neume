# Finite axes, maps, and families

Use a finite axis to name the positions a table belongs to. A pulse
named `:one` and a scale choice named `:one` belong to separate axes,
so the checker can tell which table each one can read.

## Axes and indices

Declare an axis in a top-level typed definition. Its labels must be
unique, and their order defines the order of its entries.

```neume
Pulse = axis(:one, :and, :two, :back)
Choice = axis(:home, :color, :hold)
first = Pulse.one
second = index(Pulse, :and)
```

`first` has type `Index[Pulse]`. It can select a `Pulse` entry or be
compared with another `Index[Pulse]`. Comparisons follow declaration
order. Use `ordinal(first)` when an operation needs the zero-based
integer position. Use `index(Axis, :label)` for labels that contain a
hyphen. The axis value itself has type `Axis[Pulse]`.

## Index maps

A map gives an image in the target axis for every position of the
source axis. List images in source order. Several positions can
share an image, and some target positions can be unused.

```neume
rhythm_map = index_map(Pulse, Choice, :home, :hold, :color, :hold)
mode_at_two = rhythm_map[Pulse.two]
one_step_late = index_map(Pulse, Pulse, :back, :one, :and, :two)
shifted = compose_maps(one_step_late, rhythm_map)
```

This map has type `IndexMap[Pulse, Choice]`. Use a target label or a
typed target index for each image. `compose_maps(first, second)`
follows the first map and then the second. Their shared axis must
agree. Here the result looks up the choice from the preceding pulse.

## Indexed families

`Family[Axis, T]` gives every entry the same type. Write entries in
axis order or use `tabulate` to run a function once for each point.
Supply a nominal index in brackets to select an entry.

```neume
degree_choices : Family[Choice, Integer]
degree_choices = family(Choice, 1, 3, 0)
opening = reindex(degree_choices, rhythm_map)
late_opening = reindex(degree_choices, shifted)
accents = tabulate(Pulse, fn (p) => if p == Pulse.one then 100 else 72)
velocity = accents[Pulse.two]
```

`reindex(family, map)` builds a family on the map's source axis.
For each source pulse it reads the family at that pulse's target image.
`opening` has entries `1, 0, 3, 0`, in `Pulse` order.

Use `FamilyBy` when different labels carry different types. A phrase
form might have a pattern for the call, a count for how many times it
enters, and another pattern for the answer. Give every slot a type in
the annotation. List the values in axis order.

```neume
Part = axis(:call, :repeats, :answer)
ScoreSlot = axis(:opening, :turn, :copies)
material : FamilyBy[Part, {repeats: Integer, answer: Pattern, call: Pattern}]
material = family(Part, "^1 ~ ^2 ^3", 2, "^4 ^3 ~ ^1")
order = index_map(ScoreSlot, Part, :call, :answer, :repeats)
form = reindex(material, order)
repeats = form[ScoreSlot.copies]
```

`form[ScoreSlot.copies]` has type `Integer` and
`form[ScoreSlot.turn]` has type `Pattern`. The checker follows the
known map to assign the type of each new slot during preparation. A
`FamilyBy` lookup also needs a known index. Use `Family` when a
function reads an arbitrary position and all positions have the same
entry type.
[Repeat a call before its answer](../how-to/map-rhythm-to-tuning.md#use-a-different-type-for-each-slot)

## Rhythm and tuning

`degree_grid(family)` uses one equal subdivision of a bar per integer
entry. A zero leaves the subdivision silent, and a nonzero integer
uses the same degree syntax as a `^degree` mini-notation token. Set the
score's `@root` and `@scale` to identify the frame, and use
`@tuning` for its sounding realization. `degree_grid` prepares that
pattern before playback.

An axis has 1 to 128 entries. Family preparation checks table sizes,
index domains, and the reduction budget before producing a clip.
[Map a rhythm onto a tuning](../how-to/map-rhythm-to-tuning.md) ·
[Modal degree notation](mini-notation.md) · [Tuning directives](directives.md)
