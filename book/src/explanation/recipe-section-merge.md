# Recipe sections, projections, and realization lifts

A *recipe* names a parameterization on one axis, such as pitch, rhythm,
groove, motif, form, control, space, timbre, or interaction. `neume-recipe`
resolves recipe metadata into bundles and projects bundles to metadata.
The workspace checks section/merge equations on this structure. Older
documentation called it a “recipe fibration,” which requires additional
morphism-level laws.

## What the section/merge checker proves

The theory has two sorts, `Genre` and `Bundle`, and four operations:

```text
lift            : Genre -> Bundle
project         : Bundle -> Genre
merge_genre     : Genre × Genre -> Genre
merge_bundle    : Bundle × Bundle -> Bundle
```

The checked theory is `BundleSectionMerge`. Its current operation names are
`lift`, `project`, `merge_genre`, and `merge_bundle`.

The checker enumerates two named equations:

```text
section_retraction:
  project(lift(g)) = g

merge_preservation:
  lift(merge_genre(g1, g2))
    = merge_bundle(lift(g1), lift(g2))
```

The first makes `lift` a section of `project` on the checked values. The second
makes `lift` a homomorphism for the two declared merge operations. The
implementation and finite-carrier checker are in:

- [`crates/neume-recipe/src/theories/section_merge.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/theories/section_merge.rs)
- [`crates/neume-recipe/src/laws.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/laws.rs)

A passing check proves these two equations for every assignment drawn from the
supplied finite carriers. It does not by itself construct categories of genres
and bundles.

## What a Grothendieck fibration additionally requires

A categorical fibration starts with a functor

$$
p : \mathbf{E} \to \mathbf{B}.
$$

That requires objects and morphisms in both categories, identity and
composition laws, and maps on both objects and morphisms. For each suitable
base morphism and object over its endpoint, a cartesian lift must also satisfy
a universal factorization property. An object-building function
`Genre -> Bundle` is not enough.

The reusable pieces for making that stronger claim now live in `neume-cat`:

- `Category` represents the base and total categories.
- `ProjectionFunctor` maps their objects and morphisms and checks preservation
  of source, target, identity, and composition.
- `AdmissibleLiftSystem` distinguishes lift existence, a deterministic chosen
  lift, and a cocartesian lift with a checked universal factorization
  property.

The current realization checker uses the opcartesian orientation. A
`Cocartesian` result supports an opfibration claim only over complete carriers;
on bounded or sampled carriers it is a bounded cocartesian witness.

## Why the weaker recipe algebra is still useful

The equations support a projection round trip and resolve feature merges
consistently with the declared section.

- `project(lift(g)) = g` prevents recipe resolution from silently changing
  the requested recipe metadata.
- Merge homomorphism says resolving after genre combination agrees with
  combining already resolved bundles.
- Explicit finite carriers make failures reproducible and diagnostic.

The migration should therefore wire this algebra into the stronger category
and lift interfaces, not delete it.

## Recipe bridges

A `RecipeBridge` is a finite state-based lens. It stores:

- a finite source carrier and declared target-view carrier;
- `get`, which projects a captured source state to a view;
- `put`, which updates the view while preserving hidden state;
- a complement extractor; and
- exhaustive bounded law evidence.

`RecipeBridge::from_translations` migrates a pair of forward and backward maps
by partitioning the source carrier into inverse fibers. The backward map
selects branch zero. Other source values receive stable branch indices in
source-carrier order. Capturing a source stores that index as its complement.

```text
get(state) -> view
put(state, edited_view) -> updated_state
```

The update must retain the same complement. For example, the 24-EDO to 12-TET
bridge stores whether a pitch was the even or odd member of its semitone
fiber. Editing the 12-TET view of pitch class 5 from 2 to 7 therefore produces
pitch class 15, not 14. The odd quarter-tone branch survives the edit.

Unequal fibers make some updates mathematically undefined. The 19-EDO to
12-TET bridge has both singleton and two-element fibers. A state captured from
branch one cannot be put into a singleton fiber without losing its complement,
so the operation returns a diagnostic. This is a declared partial domain, not
an approximation chosen behind the composer's back.

Construction and `check_laws` enumerate:

```text
GetPut: put(s, get(s)) = s
PutGet: get(put(s, v)) = v
PutPut: put(put(s, v1), v2) = put(s, v2)
```

GetPut is checked for every source state. PutGet is checked for every defined
source-view update. PutPut is checked for every defined pair of successive
updates. `BridgeLawEvidence` records all case counts and the number of
undefined source-view pairs, so bounded evidence never implies totality.

`RecipeBridge::identity` supplies checked identities. `compose` combines two
lenses, pairs their complements, and checks the composed finite carrier.
`BridgeRegistry::compose` exposes the same operation for registered paths.

The implementation is
[`crates/neume-recipe/src/bridge.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/bridge.rs).

## Practical flows

Two implemented flows use the same recipe registries at different levels.
The section/merge flow:

1. resolves multi-axis recipe metadata into a `NeumeGenreBundle`;
2. projects a bundle back to recipe metadata;
3. merges metadata and resolved bundles componentwise; and
4. validates the section and merge equations over supplied finite carriers.

The executable DSL flow resolves individual recipe-backed operations where
they are used: GIS walks, rhythm cycles, modal frames, and groove transforms
all consume registered recipe domains rather than duplicating their tables.

The scheduler does not automatically inject a merged `NeumeGenreBundle` into
every generalized transform or realization request. Packages instead receive
the typed values and capabilities named by their component contracts. A model
that wants the stronger categorical realization language must still register
explicit abstract and concrete categories, projection on morphisms, and
admissible-lift witnesses.

## Implementation map

| Concept | Module | Current claim |
| --- | --- | --- |
| Recipe section/merge theory | [`theories/section_merge.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/theories/section_merge.rs) | Two equations over two carriers |
| Finite checker | [`laws.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/laws.rs) | Exhaustive assignments from supplied slices |
| Multi-axis recipe implementation | [`instances/neume_genre_section_merge.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/instances/neume_genre_section_merge.rs) | Componentwise merge and resolution |
| Projection functor | [`neume-cat/src/projection.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-cat/src/projection.rs) | Bounded functor laws |
| Admissible/cocartesian lifts | [`neume-cat/src/realization_lift.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-cat/src/realization_lift.rs) | Three explicitly separated strengths |
| Recipe translations | [`bridge.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-recipe/src/bridge.rs) | State-based get/put with explicit complements, identity, composition, and bounded lens laws |

## See also

- [Reference: recipes](../reference/recipes.md)
- [Reference: genres](../reference/genres.md)
- [Explanation: genre merge algebra](./genre-merge.md)
- [Theory-indexed musical structure](./generalized-musical-structure.md)
