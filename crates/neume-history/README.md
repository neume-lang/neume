# neume-history

`neume-history` records revisions of the structure represented by a Neume
score. It can compare revisions, trace changes, and merge branches.

> **Status:** Neume is prerelease. Public APIs and repository formats may
> change without compatibility layers.

## Purpose

Record a section move and a voice rename as structural revisions. A merge
compares both changes with their common base and reports incompatible
changes to the same relation.

## Highlights

- Composition revisions and branch management.
- Three-way schema merge with explicit conflicts.
- Blame, bisect, merge-base, ancestry, and schema-at queries.
- Olog projection across one revision or a revision union.

## Use

For a Rust application, open a `SessionHistory` and call `commit_program`
with the parsed composition. The session test records sections, traces a
bar to the revision which added it, then branches and merges from a known
revision. Once you have a history directory, you can inspect its revisions
with the CLI.

```console
neume history log --dir .neume-history/
```

[Session history test](tests/session.rs) ·
[Create and inspect a history](../../book/src/how-to/composition-history.md)

## Boundaries

`panproto-vcs` supplies the versioned schema operations. This crate connects
those operations to Neume source and score identities. Your workspace can
use Git for the files alongside the structural history for the score.

## Documentation

See [Composition history](../../book/src/how-to/composition-history.md) and
[History semantics](../../book/src/explanation/semantics/10-history.md).

[MIT license](../../LICENSE)
