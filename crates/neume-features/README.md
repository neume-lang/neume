# neume-features

`neume-features` holds the typed records used to describe rhythm, pitch, and
other axes in Neume recipes and genre entries.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

A genre can group pulses in a `RhythmFeatures` record with a cycle length
and accents. Its `PitchFeatures` record stores tuning and other pitch choices.

## Highlights

- One validated feature structure per axis.
- Shared algebraic-domain primitives for optional and composable values.
- Serialization for registry data and tooling.
- Tradition-agnostic records that packages can refine with named vocabulary.

## Use

Start with the feature record for the axis you need. For instance,
`RhythmFeatures` has fields for cycle length, grouping, swing, and polymetric
layers. Use `has_metric_projection` to check whether the record supplies a
metric projection. To see how actual records are chosen and combined, read
the recipe definitions and the registered merge policy.
[Rhythm feature type and tests](src/rhythm.rs) ·
[Rhythm recipes](../neume-genres/src/rhythm_recipes.rs)

## Boundaries

The records describe choices along one axis at a time. A package can give
those choices names and supply the relations or constraints specific to its
musical model.

## Documentation

See the [genre reference](../../book/src/reference/genres.md) and
[Recipe registries](../../book/src/reference/recipes.md).

[MIT license](../../LICENSE)
