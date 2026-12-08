# neume-constraint

`neume-constraint` checks relations among scheduled notes, such as voice
crossing, melodic leaps, and parallel fifths.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

The checker groups simultaneous notes and applies the selected `RuleSet`.
For a four-part chorale, the tick and voice names locate the notes
involved in each violation. The rule index identifies the failed check.

## Highlights

- Serializable rule sets with deterministic ordering.
- Range, spacing, crossing, parallel, hidden-motion, leap, displacement, and
  dissonance checks.
- Explicit EDO-aware interval handling.
- Stable violation records carrying voices, tick, rule index, and typed cause.

## Use

To inspect violations from the terminal, run the checker over the score.
The JSON output includes typed causes. A clean check exits zero. A report
with violations is still written before the process exits with status 1.

```console
neume check examples/book/foundations/02-first-track.neu --json
```

With the default `fux_species` rules, this example reports an unprepared
dissonance on tick zero between `hats` and `kick`. The checker reads those
voices as notes, including the pitch numbers assigned to percussion.

If you already have a `BTreeMap<String, Pattern<MidiEvent>>`, pass those
voices and a `RuleSet` directly to `neume_constraint::check`.
[Checker entry point](src/checker.rs) · [Rule and violation types](src/model.rs)

## Boundaries

The checker consumes scheduled patterns. A package or application selects
the named rules and interprets the violations for its users.

## Documentation

See the [`check` command reference](../../book/src/reference/cli.md#neume-check-file---rules-name)
and the [realization boundary](../../book/src/explanation/realization-boundary.md).

[MIT license](../../LICENSE)
