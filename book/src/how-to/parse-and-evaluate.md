# Parse and evaluate a `.neu` file

Run `neume parse` to check a score's syntax and the schedule it produces.
Add `--json` to inspect only the syntax tree.

## Check the source and schedule

Substitute the score you're editing for `hello.neu`, or use the file from
the first tutorial to try a successful parse.
[Your first sound](../tutorials/01-first-sound.md)

```console
neume parse hello.neu
```

Look for the kick voice in the summary. On failure, read the first
diagnostic and its source span. For instance, a misspelled transform
can make a valid syntax tree, then fail when the scheduler looks up the
name. To see the tree on its own, run `neume parse hello.neu --json`.

## Check a draft and its laws

```console
neume check examples/drafts/typed-holes.neu --types
neume check examples/small/effects/law_checked_delay.neu --types --json
neume check examples/small/performance/downbeat_reply.neu --types --json
```

The draft lists each goal and the matching names in scope. The delay
score reports its effect laws in `law_checks`. Downbeat Reply reports
its lens comparisons in `lens_checks`. Both running scores can be checked
before opening an audio or MIDI device. When a check fails, use its
counterexample to find the input that produced the difference.
[Typed holes](../reference/typed-definitions.md#typed-holes) ·
[Worked language examples](worked-language-examples.md)

## Inspect the schedule

```console
neume-tui hello.neu
```

Enter `:schedule` to see the resolved `Pattern<MidiEvent>` for each
voice. If you've moved an offbeat with `swing`, compare the onset of
that event before and after the edit here.
[TUI commands](../reference/tui.md)

## Inspect the denoted schema

Enter `:denote` in the same buffer. This gives you a Panproto schema
of the piece. A voice and its bus are vertices, and the routing
relation between them is an edge. History and translation use this
structural view. [Architecture](../explanation/architecture.md)

## Round-trip the source through the canonical unparser

```console
neume unparse hello.neu
```

The command prints the canonical source to standard output. Run
`neume fmt hello.neu --write` to format the file in place.

## Programmatic API

From Rust you can run parsing and scheduling separately and examine the
pattern returned by the scheduler.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:parse_and_evaluate}}
```

[CLI reference](../reference/cli.md) · [Python reference](../reference/python.md)
