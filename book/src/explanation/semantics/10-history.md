# History and three-way merge

`panproto-vcs` stores composition revisions in a content-addressed DAG
and performs three-way schema merge. The locally checked contract covers
merge behavior. Verifying a categorical pushout would also require the
universal property for mediating morphisms.

## Surface

```text
neume history log    --dir DIR
neume history diff   --dir DIR --from REV1 --to REV2
neume history blame  --dir DIR --vertex VID
neume history merge-base --dir DIR --a REV1 --b REV2
```

Plus the runtime workflow: TUI save commits a revision, branch / checkout switches the working revision, merge runs the three-way merge.

## Abstract syntax

A *revision* is a 64-character hex object id (the SHA-256 of the schema bytes). A *revision record* is

```rust,ignore
pub struct RevisionRecord {
    pub revision: Revision,
    pub author: String,
    pub message: String,
    pub timestamp: u64,
    pub parents: Vec<Revision>, // 0 (genesis), 1 (normal), 2+ (merge)
}
```

## Semantic domain

The repository is

$$
\mathsf{Repo} = (\mathsf{Revs}, \mathsf{Parents}, \mathsf{Branches}, \mathsf{Head})
$$

where:

- $\mathsf{Revs} = \mathsf{Revision} \to \mathsf{Schema}$ maps revision ids to their stored schemas.
- $\mathsf{Parents} = \mathsf{Revision} \to [\mathsf{Revision}]$ is the parent relation. The graph is a DAG (no cycles).
- $\mathsf{Branches} = \mathsf{BranchName} \to \mathsf{Revision}$ is the set of named tips.
- $\mathsf{Head}$ is the currently-checked-out revision.

Content-addressing: $\mathsf{id}(\mathsf{schema}) = \mathsf{SHA{-}256}(\mathsf{serialise}(\mathsf{schema}))$. Two revisions with identical schemas have identical ids.

## Interpretation

### Commit

$$
\mathsf{commit}(\mathsf{repo}, \mathsf{schema}, \mathsf{auth}) = (\mathsf{repo}', \mathsf{rev}_{\mathrm{new}})
$$

where $\mathsf{rev}_{\mathrm{new}} = \mathsf{id}(\mathsf{schema})$ and $\mathsf{repo}'$ extends $\mathsf{repo}$ with the new revision, parented on the current $\mathsf{Head}$ (or $[]$ on genesis).

### Diff

$$
\mathsf{diff}(\mathsf{rev}_1, \mathsf{rev}_2) = \mathsf{SchemaDiff}(\mathsf{repo}.\mathsf{schemas}(\mathsf{rev}_1), \mathsf{repo}.\mathsf{schemas}(\mathsf{rev}_2))
$$

The `SchemaDiff` value enumerates added / removed / renamed vertices, added / removed edges, and constraint differences. It is canonical: the diff between $A$ and $B$ is structurally determined by their schemas.

### Semantic diff

`semantic_diff` retains that complete `SchemaDiff` and adds a deterministic
index by exact schema-node identity. Each touched node is classified as one of:

- abstract structure;
- analysis;
- realization policy;
- concrete realization;
- manual override;
- transform path;
- correspondence;
- package;
- provenance; or
- another schema-specific kind that remains explicitly named.

Each entry says whether the node was added, removed, changed kind, changed
relationships, changed value, or changed schema metadata. The classification
comes from the node's structural schema kind, not from reparsing display text.
Consumers can therefore request only policy edits or only analysis edits while
the underlying Panproto diff remains available without information loss.

### Merge

The three-way merge of two branch tips $A$ and $B$ uses their *merge base*
$M$:

$$
\begin{aligned}
&M = \mathsf{merge\_base}(A, B) \\
&\mathsf{merge}(A, B) = \mathsf{three\_way\_merge}(M, A, B)
\end{aligned}
$$

The merge base $M$ is a common ancestor of $A$ and $B$ in the parent DAG.
Categorically, a pushout would be the colimit of the V-shape
$A \leftarrow M \to B$. Establishing that claim additionally requires a named
category of schemas and morphisms, cocone injections, and a unique mediating
morphism for every competing cocone.

When both $A$ and $B$ modify the same vertex differently, the implementation
surfaces a merge conflict. The user resolves it, and the resolved schema can be
committed as a merge revision.

Every raw Panproto conflict is also exposed as a `SemanticMergeConflict`. It
contains the sorted, deduplicated identities of every involved node and the
semantic kind of each node. Conflict reporting therefore names the actual
structure, policy, transform, or override rather than reducing the conflict to
an anonymous source line.

Compatible changes merge automatically. The tests check this behavior on
structural fixtures.

## Blame

The blame walk over the DAG:

$$
\mathsf{blame}(\mathsf{rev}_{\mathrm{head}}, v) = [\mathsf{rev}_i : v\,\text{differs in}\,\mathsf{rev}_i\,\text{from any parent}]
$$

The result is the sequence of revisions where the vertex $v$ was added or modified, walking backwards from $\mathsf{rev}_{\mathrm{head}}$.

`blame_semantic` applies the existing structural blame walks and returns the
exact node identity, its semantic family at the requested revision, the
ordinary attribution for the node's introduction, and a separate attribution
for every value/constraint attached to it. A changed policy weight can
therefore be blamed independently from the policy node's introduction. The
semantic view does not maintain a second history store.

## Bisect

The bisect search:

$$
\mathsf{bisect}(\mathsf{good}, \mathsf{bad}, P) = \mathsf{first}_{\mathsf{rev}}(P(\mathsf{schema}(\mathsf{rev})) = T \land P(\mathsf{schema}(\mathsf{parent}(\mathsf{rev}))) = F)
$$

where $P : \mathsf{Schema} \to \{T, F\}$ is a user-supplied predicate. The implementation uses $O(\log N)$ schema evaluations.

## Soundness

The neume-history crate's tests at [`crates/neume-history/tests/`](https://github.com/neume-lang/neume/tree/main/crates/neume-history/tests) verify:

- Round-trip: $\mathsf{schema\_at}(\mathsf{commit}(\mathsf{repo}, s, a)) = s$.
- Diff symmetry: $\mathsf{diff}(A, B)$ inverts $\mathsf{diff}(B, A)$ (modulo direction).
- Merge identity: $\mathsf{merge}(A, A) = A$ (idempotent on the same revision).
- Independent abstract-structure and realization-policy edits merge cleanly.
- Conflicting structure edits retain the exact semantic node identity.
- Semantic blame retains both the node family and ordinary revision attribution.
- Bisect: bisecting between a good and a bad revision returns the first bad revision.

They do not locally enumerate cocones or mediating morphisms. A categorical
pushout claim therefore needs an exact link to the pinned Panproto
universal-property contract and its law evidence; absent that link, the
supported local term is “three-way schema merge.”

## What is intentionally not modelled

- **Branch policies**: which branches a user can push / merge / delete is a workflow concern; the formal semantics treats every branch identically.
- **Conflict resolution UI**: the formal merge reports conflicts as a set; the UI for resolving them (which we provide through the TUI) is not part of the semantics.
- **Submodule / cross-repository history**: a single repository carries one composition's history; cross-repository references are not modelled here.

## See also

- [Reference: CLI (`history`)](../../reference/cli.md)
- [Explanation: composition history](../composition-history.md)
- Implementation: [`crates/neume-history/src/lib.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-history/src/lib.rs).
