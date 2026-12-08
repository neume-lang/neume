# neume-cli

`neume-cli` builds the `neume` command. Use it to check a score, render it,
play it live, or pass it to another tool.

> **Status:** Neume is prerelease. Commands, flags, and output formats may
> change without compatibility layers.

## Purpose

Run `parse` to check syntax, `expand` to inspect the desugared source, and
`play --output` to render a WAV without an audio device. The CLI can also
inspect project locks, package registries, and provenance.

## Highlights

- Source parsing, canonical formatting, expansion, and linting.
- Constraint checking and structural/provenance inspection.
- Live playback, offline WAV rendering, metering, MIDI, and plugin tools.
- Foreign-language conversion and MIDI, MPE, MusicXML, Lilypond, and Reaper
  export.
- Packages, recipes, tunings, ologs, history, projects, replay, completions,
  and generated manual pages.
- Metadata-only project specification inspection and deterministic local lock
  generation.
- Versioned JSON Lines diagnostics on standard error through global
  `--diagnostic-format json`, plus complete `check --json` results.
- Textual or JSON Lines audio-fault status, exact missing endpoint identities,
  and exact-only automatic recovery through the shared runtime coordinator.
- Typed startup degradation, plugin callback, plugin GUI, and native window
  outcomes projected from their runtime owners without a CLI-owned state model.

## Use

Use `neume` from the matching release archive, or build and run the CLI at
this checkout. These commands parse the first-sound score and write one second
of its kick to a WAV.

```console
cargo run --locked -p neume-cli -- parse examples/book/foundations/01-first-sound.neu
cargo run --locked -p neume-cli -- play examples/book/foundations/01-first-sound.neu \
  --output first-sound.wav --seconds 1
```

Add `--diagnostic-format json` for newline-delimited errors and status on
standard error. Use `check --json` for the full voice-leading report on
standard output. [Install the CLI](../../book/src/how-to/install.md) ·
[Command reference](../../book/src/reference/cli.md)

## Boundaries

The CLI orchestrates library APIs; it does not maintain separate musical
registries, parsers, or runtime semantics.

Declarative project metadata and locks come from `neume-project`. The
`.neume-project` performance snapshot remains a separate `neume-live` schema.

## Documentation

See the [CLI reference](../../book/src/reference/cli.md) and the
[how-to guides](../../book/src/how-to/index.md). The
[accessibility status](../../book/src/reference/accessibility.md) records the
tested non-audio and machine-readable routes and their evidence limits.

[MIT license](../../LICENSE)
