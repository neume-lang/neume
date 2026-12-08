# neume-corpus

`neume-corpus` reads a collection of scores and pools the feature measurements
from their voices.

> **Status:** Neume is prerelease. Public APIs and persisted corpus formats may
> change without compatibility layers.

## Purpose

To estimate onset density across a corpus, import the scores as patterns,
measure each voice with the same analyzer, and pool the results in a
`FeatureDistribution`. Its sufficient statistics let you merge distributions
without reopening the scores.

## Highlights

- Corpus manifests and validated source records.
- Grammar-driven score ingestion through `neume-foreign`.
- Registered feature extraction through `neume-analysis`.
- Deterministic pooling and persistence of feature distributions.

## Use

`ingest(path, language)` imports ABC, LilyPond, Standard MIDI, or MusicXML.
Call `distill` with the resulting patterns, the analyzer registry, the names
you want, and a shared analysis context. It returns a distribution for each
selected analyzer. The tests in `corpus.rs` show how to pool a distribution
and recover it from the stored schema.
[Corpus API and tests](src/corpus.rs)

## Boundaries

The foreign-language crates own parsing and score import. The analysis
registry supplies the meaning and dimensions of each named measurement.
This crate checks those contracts while it pools the results.

## Documentation

See [Analysis is not material](../../book/src/explanation/analysis-and-material.md)
and the [crate map](../../book/src/reference/crate-map.md).

[MIT license](../../LICENSE)
