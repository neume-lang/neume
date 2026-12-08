# neume-genres

`neume-genres` supplies named recipe data for Neume genres and traditions.
It also supplies the structural counterpoint package used in the SATB book
study.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

Select a microhouse groove and a bass recipe independently. When two
inputs set the same feature, the merge policy resolves the conflict.
The counterpoint registry also names structural operations and rule families.

## Highlights

- Registry-backed genre records over nine independent feature axes.
- Default-mediated merge with explicit conflict policies.
- Named groove, bass, position, punctuation, role-scheme, and constraint data.
- Package-owned SATB frames, ranges, anchors, rule families, transposition,
  global realization, and four-part MIDI materialization.
- Deterministic lookup and composition.

## Use

Browse the live registry through the CLI:

```sh
cargo run -p neume-cli -- genres list
cargo run -p neume-cli -- genres show microhouse
cargo test -p neume-genres
```

Author a counterpoint plan from Neume source:

```neume
use org.neume.traditions.counterpoint exposing [frame, ranges, anchor, satb_plan, satb]
domains = ranges(bass=[43, 55], tenor=[48, 64], alto=[55, 72], soprano=[72, 81])
study = satb_plan([frame([0, 4, 7])], ranges=domains, anchors=[anchor(:bass, 0, 48), anchor(:tenor, 0, 55), anchor(:alto, 0, 60), anchor(:soprano, 0, 72)], rules=:chorale, maximum_candidates=32)
realized = realize(study, with=satb(), seed=17)
```

## Boundaries

Genres are composable data, not class hierarchies or universal theories.
Tradition-specific structural objects and realizers belong to packages.

## Documentation

See the [genre reference](../../book/src/reference/genres.md) and
[Genre merge algebra](../../book/src/explanation/genre-merge.md). The
[SATB counterpoint tutorial](../../book/src/tutorials/18-satb-counterpoint/index.md)
exercises the complete public package and scheduler path.

[MIT license](../../LICENSE)
