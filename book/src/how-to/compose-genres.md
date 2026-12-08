# Compose genres with default-mediated merge

Run `genres compose` with two registered genres. When the records disagree
on a scalar field, the default policy uses the second genre's value.

```console
neume genres show techno
neume genres show dub
neume genres compose techno dub
```

## Choose a policy

Compare the description from `take_right` with the description from
`take_left`. The former uses Dub's description, the latter Techno's.

```console
neume genres compose techno dub --policy take_left
neume genres compose techno dub --policy error
```

The second command reports the first unequal conflict. Policies
`mean_numeric`, `min_numeric`, and `max_numeric` only handle numeric
conflicts. The two descriptions are strings, so they cause an error
under those policies.

## Inspect the result

The CLI prints the merged record as JSON under the name `techno + dub`.
Pass `--name` to rename it. Register the merged record in your application
if you want to look it up later.

## Programmatic API

`compose_registered` uses the default. Use `merge_with_policy` when a
caller needs to select the policy or supply the name.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:compose_genres}}
```

## In a `.neu` file

Import source modules to put a Techno pulse and a Dub skank in one section.
Copy `examples/modules/genres` beside the score and choose a recipe for each
axis.

```neume
import 'genres/techno'
import 'genres/dub'

theory pitch  : dorian
theory rhythm : four_on_floor

section 'blend' bars 0..4 voices [techno_pulse, dub_skank]
```

[Genre reference](../reference/genres.md) ·
[Recipe reference](../reference/recipes.md) ·
[Genre merge algebra](../explanation/genre-merge.md) ·
[Recipe sections and merge](../explanation/recipe-section-merge.md)
