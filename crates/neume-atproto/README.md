# neume-atproto

`neume-atproto` reads and writes the editable syntax of Neume programs
as AT Protocol Lexicon JSON. It also prepares and checks score revisions
that carry the program, exact source, and selected attachments.

> **Status:** Neume is prerelease. The supplied publication client uses a
> local test PDS.

## Purpose

A collaborator can edit a voicing in the `.neu` file or its typed JSON
tree. Both belong to the same revision. Its URI and CID still identify
it after the composition record selects a newer revision.

## Highlights

- Typed statements, expressions, mini-notation, and their component values.
- An inline program for a small score and a checked JSON blob for a large one.
- Parent and remix references, checked bundles, and short audio previews.
- Schema graph and record identity checks through Panproto.

## Use

From the workspace root, write the jazz study as JSON and read it back
as canonical Neume source.

```console
cargo run --locked -p neume-atproto -- encode-program \
  examples/book/tonal-jazz-keyboard/02-voice-the-cadence.neu > program.json
cargo run --locked -p neume-atproto -- decode-program program.json
```

Use `preview-program` to put that tree into a revision. Use `preview`
if you want a small projection of an already realized score. In the
editable form, imports are carried in the tree, and a checked project
bundle can carry their files. [Sharing a program](../../book/src/how-to/share-a-program.md)

## Boundaries

This workspace crate checks syntax and records. The local JS client
does the PDS writes and retrieves the exact revisions. Meaning and
playback of imported source depend on Neume, the required packages,
and the selected host resources.

## Documentation

[Score sharing](../../book/src/reference/score-sharing.md) ·
[Publish and import locally](../../integrations/atproto/README.md) ·
[Lexicons](lexicons/) ·
[MIT license](../../LICENSE)
