# Composition history and merge

Composition history stores revisions of a program's schema in a
content-addressed directed acyclic graph. Diffs and three-way merges work
on schema elements. Blame can follow an individual vertex.

## In plain terms

When you save a `.neu` file through the TUI, the denote pass emits a panproto Schema and the schema is committed as a revision in a panproto-vcs repository. `neume history` walks the repository:

- `history log` shows the revision DAG.
- `history diff --from REV1 --to REV2` shows the structural difference between two revisions.
- `history blame --vertex VID` walks the DAG and reports the last revision that touched a given concept.
- `history merge` (used internally by the runtime) performs three-way schema merge.

Versioning at the schema level means a rename of a bus or a voice is one structural edit, not dozens of touched lines.

## The repository

The repository lives in a hidden directory next to the `.neu` file (typically `.neume-history/`). The implementation is a thin facade over `panproto-vcs` at [`crates/neume-history/src/lib.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-history/src/lib.rs):

```rust,ignore
pub struct History { /* private Panproto repository */ }

impl History {
    pub fn init(path: &Path) -> Result<Self>;
    pub fn open(path: &Path) -> Result<Self>;
    pub fn head(&self) -> Result<Option<Revision>>;
    pub fn commit_schema(
        &mut self,
        schema: &Schema,
        message: &str,
        author: &str,
    ) -> Result<Revision>;
    pub fn branch(&mut self, name: &str, at: Revision) -> Result<()>;
    pub fn checkout(&mut self, branch: &str) -> Result<()>;
    pub fn merge(&mut self, branch: &str, author: &str) -> Result<MergeOutcome>;
    pub fn revisions(&self) -> Result<Vec<RevisionRecord>>;
    pub fn schema_at(&self, rev: Revision) -> Result<Schema>;
    pub fn olog_at(&self, rev: Revision) -> Result<Olog>;
    pub fn olog_of_all_revisions(&self) -> Result<Olog>;
    pub fn diff(&self, from: Revision, to: Revision) -> Result<SchemaDiff>;
    pub fn classify(&self, from: Revision, to: Revision) -> Result<CompatReport>;
    pub fn is_ancestor(&self, ancestor: Revision, descendant: Revision) -> Result<bool>;
    pub fn bisect(&self, good: Revision, bad: Revision, predicate: impl Fn(&Schema) -> bool) -> Result<Revision>;
    pub fn path(&self, from: Revision, to: Revision) -> Result<Vec<Revision>>;
    pub fn path_diffs(&self, from: Revision, to: Revision) -> Result<Vec<SchemaDiff>>;
    pub fn merge_base(&self, a: Revision, b: Revision) -> Result<Option<Revision>>;
    pub fn blame_vertex(&self, head: Revision, vertex_id: &str) -> Result<Attribution>;
    pub fn blame_edge(&self, head: Revision, edge: &Edge) -> Result<Attribution>;
    pub fn blame_constraint(
        &self,
        head: Revision,
        vertex_id: &str,
        sort: &str,
    ) -> Result<Attribution>;
}
```

A `Revision` is a 64-character hex object id (the SHA-256 of the schema bytes). Content-addressed: two revisions with identical schemas hash to the same id, so "I have the same state as you" is a hash comparison.

## What a schema diff looks like

Consider a small change: renaming a voice from `kick` to `kick_909`. At the text level this touches every line that mentions `kick`:

```diff
- voice kick on drums = "bd ~ bd ~"
+ voice kick_909 on drums = "bd ~ bd ~"
- param kick.drum_drive = 1.15
+ param kick_909.drum_drive = 1.15
- send kick -> room amount=-12
+ send kick_909 -> room amount=-12
- section 'main' voices [kick, hat]
+ section 'main' voices [kick_909, hat]
```

At the schema level, the same change is *one* edit: the `Voice` vertex's `name` field changed from `kick` to `kick_909`; every edge referencing that vertex tracks the rename automatically because edges hold *vertex ids*, not vertex names.

The `SchemaDiff` type produced by `history diff` is exactly this structural view: one rename, plus a list of edges that now refer to the renamed vertex. A reviewer sees one logical change, not seven.

## Three-way merge

When two collaborators edit the same `.neu` file (one renames a voice, the other tweaks the transform chain on that voice), a text merge can produce conflicts on every touched line. A schema merge sees them as orthogonal: the rename touches vertex name; the transform chain touches a downstream constraint. The merge resolves automatically.

Conflicts that *are* genuinely incompatible (both collaborators rename the
same voice differently) appear in `MergeOutcome::conflicts`; `is_clean()`
distinguishes a conflict-free outcome. The user resolves the reported
conflicts before committing the intended schema.

The merge implementation is in `panproto-vcs`; `neume-history` delegates to it.

## Bisect

`history bisect` is the binary-search analogue of `git bisect`. Given a known-good revision and a known-bad revision plus a predicate `Schema -> bool`, it finds the first revision where the predicate flipped:

```rust,ignore
let bad_rev = history.bisect(good, bad, |schema| {
    schema.vertices.contains_key(&"voice_kick".into())
})?;
```

Useful for finding the commit that broke a voice or a transform. The bisect explores $O(\log N)$ revisions of the $N$ between `good` and `bad`.

## Olog projection at a revision

`history olog --rev REV` projects the schema at that revision into a Spivak olog (see [Explanation: olog projection](./olog-projection.md)). The DOT output is renderable through Graphviz; the result is a categorical knowledge graph of the program at that point in time.

`history olog --union` is the union of every revision's olog: concepts that ever appeared in the history, regardless of whether they still exist at HEAD. Useful for retrospective analyses.

## Blame

`history blame --vertex VID` walks the commit DAG backwards from HEAD and reports the chain of attributions for the named vertex:

```text
[2026-05-20] Aaron added vertex Voice(kick)
[2026-05-21] Aaron changed Voice(kick) body to "bd ~ bd ~ |> humanize(4, 3)"
[2026-05-22] (collaborator) renamed Voice(kick) to Voice(kick_909)
```

The blame walks vertex-by-vertex, so a rename does not break the chain (the vertex id is stable across renames; only the `name` field changes).

## Uses of structural history

Use structural history for edits and queries tied to score entities.

- **Rename refactors are atomic.** Rename a voice from `kick` to `kick_909`; one schema edit. The diff shows one change. The diff ties all renamed references to one vertex.
- **Three-way merge is reliable.** Two people editing different voices in the same file produce a clean merge automatically.
- **Olog and bisect compose with the version control.** "Show me the olog at the revision that first introduced `bus stab`" is one command.

The trade-off is that the repository is opaque to a text-diff tool: a developer reviewing a `git diff` of the `.neume-history/` directory sees binary blobs. The diff tooling lives in `neume history diff`, not in `git diff`.

## See also

- [Reference: CLI (`history`)](../reference/cli.md)
- [Explanation: olog projection](./olog-projection.md)
- [Explanation: semantics: history and three-way merge](./semantics/10-history.md)
- Implementation: [`crates/neume-history/`](https://github.com/neume-lang/neume/tree/main/crates/neume-history).
