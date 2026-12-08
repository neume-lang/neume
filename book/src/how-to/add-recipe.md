# Add a recipe to the registry

A *recipe* names a set of features on one musical axis. To use
`theory pitch : my_pitch_model` in a score, add `my_pitch_model` to the
compiled pitch registry. This example copies a twelve-tone recipe so you
can verify the modulus by comparing pitches an octave apart.

## Compiled-in recipe

Open `PITCH_RECIPES` in the pitch registry. Add a record to the table
initializer, using the same name for the lookup key and the record.
For your own model, describe the features you chose in `notes`.
[Pitch registry source](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/pitch_recipes.rs)

```rust,ignore
m.insert(
    "my_pitch_model",
    PitchFeatures {
        name: "my_pitch_model".into(),
        cardinality: finite_quotient(12, Some(QuotientKind::Torus)),
        interval_group: group_abelian(&["T1"]),
        octave_equivalence: true,
        cents_per_step: Some(100.0),
        pc_modulus: Some(12),
        notes: "An author-defined feature record.".into(),
        ..PitchFeatures::new()
    },
);
```

## Verify

Run both commands from the edited checkout. The first shows the
new name in the axis registry. The second shows the resolved fields.

```console
cargo run --release --locked -p neume-cli -- recipes --axis pitch list
cargo run --release --locked -p neume-cli -- recipes --axis pitch show my_pitch_model
```

Add `theory pitch : my_pitch_model` to a score and parse it with the CLI
from the edited checkout. Check that two pitches an octave apart have the
same class. Include the new entry in the registry's inventory test.

## Share material in a project

Put reusable patterns and declarations in a source module and import it.
To publish typed vocabulary or an independent implementation, follow the
external-package guide. [Source modules](https://github.com/neume-lang/neume/tree/main/examples/modules) ·
[Author an external musical package](author-external-package.md)

## Bridge two recipes

Suppose several source values have the same target view. When you
edit that view, you need to know which source branch to put the edit
back into. A `RecipeBridge` records that branch as a *complement*.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:recipe_bridge}}
```

Pass the finite domains and maps to `RecipeBridge::from_translations`.
Construction groups the source values that share a target and checks
GetPut, PutGet, and PutPut over those carriers.

For an edit, call `capture` on a source value, `get` its view, then `put` a
new view into the captured state. `put` preserves the complement branch.
If the new target value has no source value on that branch, `put` returns
an error. Use `evidence()` to inspect checked case counts and whether the put
domain is total. `identity` and `compose` construct checked bridges with the
same laws.

## See also

- [Reference: recipes](../reference/recipes.md)
- [Reference: genres](../reference/genres.md)
- [Explanation: recipe sections and merge](../explanation/recipe-section-merge.md)
- Implementation: [`crates/neume-genres/`](https://github.com/neume-lang/neume/tree/main/crates/neume-genres), [`crates/neume-recipe/`](https://github.com/neume-lang/neume/tree/main/crates/neume-recipe).
