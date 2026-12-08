# neume-analysis

`neume-analysis` turns a timed pattern into measurements such as pitch-class
counts, onset density, or contour.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

Use the same analyzer and context when comparing pitch-class counts.
A distance calculation then compares the same pitch classes in both vectors.

## Highlights

- Analyzer registry with stable names and feature-axis metadata.
- Built-in pitch, rhythm, contour, density, and motion-oriented analyzers.
- Declared metrics, dimensions, and symmetry properties.
- Finite law checks over representative pattern actions.

## Use

Start with `PcHistogram::new(12)` for a 12-class histogram and use `AnalysisCtx`
to set the tuning and meter of the input. The built-in tests include a direct
check of the histogram on a constructed `Pattern<MidiEvent>`. For a search
objective, use the scoring functions and record the analyzer names with the
objective. [Built-in analyzers and tests](src/builtins.rs) ·
[Objective scoring](src/objective.rs)

## Boundaries

An analyzer reads material. Realization and source editing use the resulting
feature vector as evidence or an objective through their own interfaces.

## Documentation

See [Analysis is not material](../../book/src/explanation/analysis-and-material.md)
and the [crate map](../../book/src/reference/crate-map.md).

[MIT license](../../LICENSE)
