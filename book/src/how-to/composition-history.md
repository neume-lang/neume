# Diff and merge composition history

Use structural history to trace a voice by its identity after a rename,
or to see how moving a section changed the score's structure.

## Initialise history

With history enabled, saving in the TUI creates the history directory
on the first save. An embedding application can open the history
directly and record the corresponding revision.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:composition_history}}
```

## Inspect revisions

```console
neume history log --dir .neume-history/
```

Choose two revision IDs from the log. Use the earlier one for `REV1` and
the later one for `REV2`.

## Show the schema at a revision

```console
neume history concepts --dir .neume-history/ --rev REV1
```

Find the voice under its old name. The output lists the vertices of
the revision's schema.

## Diff two revisions

```console
neume history diff --dir .neume-history/ --from REV1 --to REV2
```

If the voice kept its identity, look for a rename entry. The diff
also lists changes to edges and constraints, e.g. a change to how
the voice is routed.

## Blame

Use the vertex ID from the history to find the revisions that touched
it. This works across renames. When all you know is a bar, look up
the statement whose range covers that bar.

```console
neume history blame --dir .neume-history/ --vertex VID --rev REV2
neume history blame-bar --dir .neume-history/ --bar 16
```

## Merge base

```console
neume history merge-base --dir .neume-history/ --a REV1 --b REV2
```

This gives the lowest common ancestor, if one exists. Use it to see
which revision a three-way merge would compare both branches against.

## Is-ancestor

```console
neume history is-ancestor --dir .neume-history/ --ancestor REV1 --descendant REV2
```

Exit status 0 confirms that the first revision is an ancestor of the second.
Status 1 means the second revision has no such ancestor.

## Olog at a revision

An *olog* names the concepts and relationships in the schema. To see
where the old voice went, draw the schema at the earlier revision.
`--union` gathers the concepts across revisions.

```console
neume history olog --dir .neume-history/ --rev REV1 --format dot > olog.dot
dot -Tpng olog.dot -o olog.png
neume history olog --dir .neume-history/ --union --format concepts
```

## Branch and three-way merge

Create a branch at the revision where you want another arrangement
to start. When the branch has changes to bring back, merge it into
the current branch.

```console
neume history branch --dir .neume-history/ --name alternate --at REV1
neume history merge --dir .neume-history/ --branch alternate --author arranger
```

The merge compares each tip with the common base. If both branches
changed the same relationship incompatibly, inspect the reported
conflict before using the result.

## Bisect a structural regression

```console
neume history bisect --dir .neume-history/ --good GOOD --bad BAD --vertex stmt.4
```

Given endpoints with different answers for that vertex, the command
finds the first revision on the path where the vertex exists.

[History commands](../reference/cli.md) ·
[How structural merge works](../explanation/composition-history.md) ·
[History semantics](../explanation/semantics/10-history.md)
