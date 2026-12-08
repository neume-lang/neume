# Recipe registries

A *recipe* names a feature record for one musical axis. The
`four_on_floor` rhythm recipe gives a generator a grid with a defined
pulse structure.

| Axis | Module | What it parameterises |
| --- | --- | --- |
| `pitch` | [`pitch_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/pitch_recipes.rs) | Tuning system, mode, scale |
| `rhythm` | [`rhythm_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/rhythm_recipes.rs) | Meter, grouping discipline, accent discipline |
| `groove` | [`groove_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/groove_recipes.rs) | Swing, micro-timing, push-pull |
| `motif` | [`motif_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/motif_recipes.rs) | Transformation algebra (transposition, inversion, augmentation) |
| `form` | [`form_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/form_recipes.rs) | Long-form structure (rondo, sonata, microhouse arrangement, ...) |
| `control` | [`control_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/control_recipes.rs) | Surface mappings (controller layouts, sensor protocols) |
| `space` | [`space_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/space_recipes.rs) | Spatial encoding (stereo, ambisonic, multichannel) |
| `timbre` | [`timbre_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/timbre_recipes.rs) | Synthesis-method choice, spectral structure |
| `interaction` | [`interaction_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/interaction_recipes.rs) | Voice-leading discipline, coincidence policy |

A `theory AXIS : RECIPE_NAME` declaration binds the program to one recipe on one axis. A `genre` (a coherent multi-axis bundle of recipes) is a record over multiple axes; see [Reference: genres](./genres.md).

## Surface

```neume
theory pitch  : dorian
theory rhythm : four_on_floor
theory groove : swing
theory motif  : western_pitched
```

Recipe lookup happens at the semantic-check pass: an unknown recipe name is reported with a "available recipes on axis X: ..." diagnostic.

## CLI inspection

List every recipe on the selected axis.

```text
neume recipes --axis pitch list
neume recipes --axis rhythm list
neume recipes --axis groove list
```

Read the parameters of one recipe.

```text
neume recipes --axis pitch show dorian
neume recipes --axis rhythm show four_on_floor
```

## Recipe resolution and merge

The generic recipe registry resolves a genre key into a bundle and projects a
bundle back to its key. Its finite checker verifies
`project(lift(g)) = g` and that resolution commutes with the declared
default-mediated merge. The checker covers section and merge-homomorphism laws. The morphism-level
abstraction for Grothendieck fibrations lives in `neume-cat`.
[Recipe sections, projections, and realization lifts](../explanation/recipe-section-merge.md)

## Recipe sample (pitch axis)

Use `neume recipes --axis pitch list --json` for the full set.

| Recipe | Tuning | Mode / scale |
| --- | --- | --- |
| `12tet` | 12-TET | Twelve pitch classes |
| `dorian` | 12-TET | Dorian |
| `phrygian` | 12-TET | Phrygian |
| `harmonic_minor` | 12-TET | Harmonic minor |
| `pentatonic_minor` | 12-TET | Minor pentatonic |
| `blues_scale` | 12-TET | Blues scale |
| `sruti_22` | 22-shruti microtonal | Indian classical |
| `maqam_24edo` | 24-EDO | Quarter-tone maqam feature bundle |
| `pelog` | Gamelan pelog tuning | Seven-tone pitch collection |
| `slendro` | Gamelan slendro tuning | Slendro 5-tone |

The compiled records live beside their lookup functions.
[`pitch_recipes.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-genres/src/pitch_recipes.rs)

## See also

- [Reference: genres](./genres.md) for multi-axis bundles.
- [Recipe sections, projections, and realization lifts](../explanation/recipe-section-merge.md) for the checked laws and categorical migration.
- Implementation: [`crates/neume-genres/src/`](https://github.com/neume-lang/neume/tree/main/crates/neume-genres).
