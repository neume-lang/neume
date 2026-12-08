# Apply transforms to a voice

The pipe `|>` passes a pattern on the left to the transform on the right.
Listen for the changed spacing between the hi-hat notes.

```neume
percussion drums = kit :default
voice hat on drums = "hh*8" |> swing(7, 16)
```

Read `swing(7, 16)` as moving an odd-grid onset by seven ticks on a
16-tick grid. If you're trying a different pattern, look at `:schedule`
in the TUI to see which notes actually fall on that grid.

## Compose into a named transform

Name the transform to apply the same timing and velocity changes to the
kick, snare, and hi-hat voices. Write `__in__` where the input pattern goes.

```neume
transform groove = __in__ |> swing(7, 16) |> humanize(4, 3) |> velocity_arc(0, 16, 10, 0.82)

voice kick  on drums = "bd ~ bd ~" |> groove
voice snare on drums = "~ sd ~ sd" |> groove
voice hat   on drums = "hh*8"      |> groove
```

## Seeded transforms

`humanize(4, 3)` can move an onset by up to four ticks and a velocity
by up to three units. To keep the random stream fixed when you move the
expression in the file, give the call a seed.

```neume
voice hat on drums = "hh*8" |> humanize(4, 3, 17)
```

With the seed omitted, Neume derives the stream from the composition
seed and the position of the transform in the expression.

## Order matters

Reverse the operators in `groove` and compare the onsets. The original
swings the grid before adding random offsets. If you humanize first, an
offset can move a note off the grid that `swing` acts on.

## Use transforms with combinators

Put parentheses around the sequence to apply one transform across all of
its patterns.

```neume
let intro = "bd ~ ~ ~"
let main_groove = "bd ~ bd hh"
let outro = "bd ~ ~ hh"
voice drums on kit = (intro >> (main_groove |> repeat(12)) >> outro) |> phrase(:breathe, 16, 0.18)
```

Here `repeat(12)` applies only to the middle pattern, and the contour
runs from the intro through the outro. The pipe binds less tightly than
`>>` (sequence) and `||` (stack).

[Transform reference](../reference/transforms.md) ·
[Drum timing example](../tutorials/03-microhouse/02-drums.md) ·
[Transform semantics](../explanation/semantics/06-transforms-and-optics.md)
