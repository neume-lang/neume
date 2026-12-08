# Compositional lenses

A `Lens[Whole, Part]` reads a part of a value and puts a replacement
back into that whole. Store a lens in a record, pass it to a function,
or export a closed lens type through a module signature.

## Create and use a lens

An annotation lets `field_lens(:field)` infer the whole from its type.
The open row in this example lets the same lens retain rhythm,
articulation, and any other fields the caller supplies.

```neume
melody : Lens[{interval: Integer | rest}, Integer]
melody = field_lens(:interval)
motif = {interval=2, pulses=3}
original = view(melody, motif)
raised = set(melody, motif, 4)
shifted = over(melody, motif, fn(step) => step + 1)
```

You can also write `field_lens(motif, :interval)` to infer a concrete
lens from the type of `motif`. Pass any whole of that type when you
use the lens. `view` returns the focus. `set` returns a new whole
with the replacement. `over` reads the focus, applies a function
and puts the result back.

For a focus computed from several fields, write `lens(get, put)`. Give
the getter type `Function[Whole, Part]` and the setter type
`Function[Whole, Part, Whole]`. They must be pure, with matching types.
The setter receives the old whole so it can carry the surrounding
material forward.

In [Two Landings](https://github.com/neume-lang/neume/blob/main/examples/small/performance/arrival_lens.neu),
the interval is a signed count of degrees from the anchor to the
landing. Writing a new interval places the landing relative to the anchor.

```neume
distance(phrase: {anchor: Integer, landing: Integer}) = phrase.landing - phrase.anchor
place(phrase: {anchor: Integer, landing: Integer}, steps: Integer) = update(phrase, landing=phrase.anchor + steps)
arrival = lens(distance, place)
check lens arrival over [[{anchor=2, landing=3}, {anchor=4, landing=2}], [-2, 0, 2]]
```

The complete score exports this lens from the `Response` module,
stores it in `phrase.focus`, and passes it to `one_step_higher`.
That function applies the lens to a phrase starting on degree three.
The first bar lands on degree one. The second lands on degree two.

```console
neume check examples/small/performance/arrival_lens.neu --types --json
neume play examples/small/performance/arrival_lens.neu --output two-landings.wav
```

Change `steps + 1` in `one_step_higher` to `steps + 2`. Render again
and listen to the second bar rise from its approach back to the
degree it starts on. With the original setting the second bar repeats
the approach degree at its landing.

## Compose lenses

`compose_lenses(outer, inner)` first reaches the outer part and then
the part within it. When you put a value back, the inner setter
updates that intermediate value before the outer setter puts it into
the whole. The inner lens's updated whole must fit the outer focus
exactly.

In Call and Weave, `compose_lenses(reply, field_lens(phrase.reply, :contour))`
reaches the degree family inside the reply. Compose with
`field_lens(phrase.reply, :placement)` to reach the map from pulses
to landmarks. First raise the contour to get Lift. Then move the
landing in the raised reply to get Tuck.
[Call and Weave with lenses](https://github.com/neume-lang/neume/blob/main/examples/small/performance/lens_call_and_weave.neu)

## Check the lens laws

```neume
check lens melody over [[{interval=2, pulses=3}, {interval=5, pulses=1}], [1, 2, 4]]
```

The first list supplies wholes. The second supplies replacement parts.
Either can be a named list. An open record lens is specialized to the
whole type supplied for this check.

| Law | What preparation compares |
| --- | --- |
| GetPut | For each whole, putting back the part just read returns that whole. |
| PutGet | For each whole and replacement, reading after the update returns that replacement. |
| PutPut | For each whole and ordered pair of replacements, writing twice gives the same whole as making only the second replacement. |

Preparation compares the supplied values. Use closed records, tuples,
lists, variants, finite indices, maps, or families of degrees. To check
edits that will become notes, check the degree or rhythm data before
you call `degree_grid`. A lens can focus a `Pattern` field during
score preparation.

A check covers the values you supply and can make up to 16,384
comparisons. The original Two Landings score reports 26 comparisons
for `arrival` under `lens_checks`. In a copy of the score, change
`place` in the module so its body returns `phrase`. Check the copy.
`PutGet` reports the request to set the interval to −1 and the
observed interval of −2. Restore the setter and check again.

To rehearse the same failure during performance, make the following
edit in a copy of the lens version of Call and Weave. Replace the
`register = compose_lenses(...)` line with these definitions.

```neume
read_register(state: {reply: {degree_lift: Integer}, rhythm: {dense: Bool}}) = state.reply.degree_lift
ignore_register(state: {reply: {degree_lift: Integer}, rhythm: {dense: Bool}}, steps: Integer) = state
register = lens(read_register, ignore_register)
```

Reload with Alt-r and open F3 for the `register` counterexample. The
TUI continues playing the last prepared patch. Undo the edit and
reload to adopt the source again.
[Formal laws](../explanation/semantics/06-transforms-and-optics.md) ·
[Lenses in a live patch](../how-to/route-midi-in.md#focus-intervals-and-timing-with-lenses)
