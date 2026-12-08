# Genre registry

A *genre* groups feature records for axes such as pitch, rhythm, and groove.
It can also supply parameter values and preferences across axes. Inspect the
records to see which values a merge will combine or replace.

## Surface

Use the CLI to list the compiled genre bundles, read one record, or
combine a group of named bundles.

```console
neume genres list
neume genres show techno
neume genres compose techno dub
```

In a `.neu` file, a `theory` declaration selects a recipe on an axis.
Use `import 'genres/techno'` to load bindings from a source module at
`genres/techno.neu`.
[Recipes](recipes.md) ·
[Source modules](https://github.com/neume-lang/neume/tree/main/examples/modules)

## Genre as a record

The Rust `Genre` type exposes `name`, `description`, and an optional
feature record for each of the nine axes. A missing record leaves that
axis unconstrained. `parameter_bindings` supplies values keyed by
`axis.parameter`. `pattern_preferences`, `interaction_recipes`, and
`generator_preferences` describe choices an application can make.
`refines` lists upstream genres and `references` records sources.
Run `neume genres show techno` to see those fields together.

## Bundled mathematical genres

The table gives examples from the compiled registry. Use
`neume genres list --json` for the complete inventory.

| Genre | Description |
| --- | --- |
| `western_12tet` | Western 12-TET, 4/4 meter, and sectional pop form. |
| `free_atonal` | A context for free atonal composition. |
| `arabic_maqam` | A feature bundle informed by Arabic maqam. |
| `modal_jazz` | A feature bundle informed by modal jazz. |
| `techno`, `dub` | Production-oriented bundles that we use in the merge example. |

Each record describes selected musical features. See the sources and
modeling limits before using a bundle to describe a tradition.
[Representing musical traditions](../explanation/representing-traditions.md)

## Composition by default-mediated merge

Two genres compose with a recursive, default-mediated merge:

```text
neume genres compose techno dub
```

Equal values remain unchanged, default-valued fields yield to non-default fields, objects merge recursively, and arrays concatenate with order-preserving deduplication. Scalar conflicts are resolved by a `ConflictPolicy`. The default is `take_right`, so the later genre wins scalar conflicts.

```text
neume genres compose techno dub --policy take_right
neume genres compose techno dub --policy take_left
neume genres compose techno dub --policy error
```

On a declared bounded, merge-closed, fixed-shape `PitchFeatures` carrier,
`check_monoid_model` enumerates every assignment from that carrier:
`Default::default()` is a two-sided identity and composition is associative.
Equal operands are idempotent. The operation is not commutative, and this
bounded result is neither a proof for all `PitchFeatures` nor a claim that
arbitrary JSON merging satisfies the universal property of a categorical
colimit. See [Explanation: genre merge algebra](../explanation/genre-merge.md).

## Conflict policies

Registered in [`crates/neume-genres/src/conflict_policies.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/conflict_policies.rs):

| Policy | Conflict resolution | Scalar laws |
| --- | --- | --- |
| `take_left` | Return the left value. | Associative and idempotent; not commutative. |
| `take_right` | Return the right value (default). | Associative and idempotent; not commutative. |
| `mean_numeric` | Return the arithmetic mean; reject non-numbers. | Commutative and idempotent; not associative. |
| `min_numeric` | Return the smaller number; reject non-numbers. | Associative, commutative, and idempotent. |
| `max_numeric` | Return the larger number; reject non-numbers. | Associative, commutative, and idempotent. |
| `error` | Keep equal values and reject unequal values. | Idempotent partial operation, not a total monoid. |

These laws describe the scalar resolvers. Ordered array union remains noncommutative. User-defined policies are registered through `register_policy` and carry no automatic law guarantee.

## See also

- [Reference: recipes](./recipes.md) for per-axis recipes.
- [Explanation: genre merge algebra](../explanation/genre-merge.md)
- [How-to: compose genres](../how-to/compose-genres.md)
- Implementation: [`crates/neume-genres/src/genre.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/genre.rs).
