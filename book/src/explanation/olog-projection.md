# Olog projection

A *Spivak olog* [@spivak2012olog] presents concepts as objects in a
finite category and labelled relations as arrows. `neume-olog` projects the
vertices and edges of a Panproto schema onto those objects and arrows.
[Olog crate](https://github.com/neume-lang/neume/tree/main/crates/neume-olog)

## In plain terms

A program's olog represents voices, buses, sends, groups, transforms, and
recipes as concepts. Its arrows describe routing, parameter mapping, and
transform application.

You ask the olog questions like:

- Which voices flow into the `room` send?
- What is the shortest route from `voice kick` to `send bus_comp`?
- What concepts exist in the program that did not exist three revisions ago?

The TUI's `:olog` command and the CLI's `neume olog` subcommand expose these queries; the output can be rendered as Graphviz DOT for visual inspection.

## The olog model

Formally an olog is a small category $\mathcal{C}$ together with:

- Each object labelled with a noun phrase (the *concept*).
- Each arrow labelled with a verb phrase (the *relation*).
- Equations between paths (so that two routes between the same concepts must produce the same arrow).

The categorical axioms force the labels to be coherent: the composition `kick is routed through drums_mix is routed through bus_comp` must equal `kick is routed through bus_comp` if both paths exist, or one of them must not.

In neume, the concepts and relations come from the program schema:

| Schema element | Olog role |
| --- | --- |
| `Voice` vertex | concept "voice X" |
| `Bus` vertex | concept "bus B" |
| `Send` vertex | concept "send S" |
| `Transform` vertex | concept "transform T" |
| `Recipe` vertex | concept "recipe R" |
| edge "voice X plays on bus B" | arrow `voice X --plays-on--> bus B` |
| edge "bus B sends to send S" | arrow `bus B --sends-to--> send S` |
| edge "transform T applies to voice X" | arrow `transform T --applies-to--> voice X` |

The conversion is `Olog::from_schema(schema) -> Olog`, in [`crates/neume-olog/src/lib.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-olog/src/lib.rs).

## The generalized architecture projection

`architecture_olog()` builds one presentation from Neume's canonical
Panproto schemas for identity, context, diagrams, regions, analyses,
transforms, realizations, and packages. This is the schema-level map behind
cross-cutting questions: it shows, for example, the path from a realization
result to its correspondence and provenance, and from a registry projection
to an installed package projection.

The union is deliberately structural:

- a concept with the same name and kind in two schemas is shared;
- a coincident name with a different kind is qualified by its schema family;
- no coercion is invented to make two unlike carriers appear equivalent;
- no edge is added merely because two record payloads happen to have similar
  fields.

Two schemas can use `identity` for different kinds of records. The union
keeps the canonical identity concept and the qualified local concept
separate so a query can distinguish them.

`architecture_query_path` executes named schema-path queries. These paths are
relationship templates, not answers about a particular score. The
identity-preserving instance queries consume canonical structural carriers:

| Question | Query |
| --- | --- |
| Which notes realize this abstract member? | `realizing_entities(result, member)` follows correspondence branches. |
| Which transform introduced this pitch? | `introducing_transform(result, pitch)` follows the concrete-entity trace into the derivation graph. |
| Which regions have competing analyses? | `competing_analysis_regions(overlays)` groups distinct stable analysis identities. |
| Which policy selected this doubling? | `explain_doubling(request, result, member)` returns the full policy, branch evidence, derivation nodes, and provenance. |
| Which package supplied this operation? | `operation_packages(result, operation)` follows structural provenance without parsing display text. |

The doubling query deliberately does not invent a more specific causal term
than the evidence records. Package-defined branch or derivation payloads may
name the decisive term; the generic layer returns those payloads intact.
Both `neume olog query ...` and the TUI's `:olog ...` command delegate to these
same functions, so interactive and batch inspection cannot disagree about
correspondence or provenance traversal.

## Olog operations

The neume-olog crate exposes a small algebra over ologs:

| Operation | What it does |
| --- | --- |
| `Olog::empty()` | The trivial olog (no concepts, no arrows). |
| `Olog::from_theory(theory)` | Build an olog from a panproto Theory's sorts and operations. |
| `Olog::from_schema(schema)` | Build an olog from a panproto Schema (the program-level projection). |
| `architecture_olog()` | Unite all generalized architecture schemas without coercing kind conflicts. |
| `architecture_query_path(olog, query)` | Execute a named architecture relationship query. |
| instance query functions | Traverse stable correspondence, analysis, derivation, policy, and provenance identities. |
| `Olog::union(a, b)` | Coproduct: disjoint union of concepts and arrows. |
| `Olog::rename(o, f)` | Apply a renaming function to concept names; functoriality is enforced. |
| `Olog::intersect(a, b)` | Categorical intersection: concepts that exist in both. |
| `Olog::rooted_at(concept)` | Slice category: olog of concepts reachable from `concept`. |
| `Olog::reverse()` | Dualisation functor: reverse every arrow. |
| `Olog::transitive_closure()` | Add arrows for every path. |
| `Olog::has_directed_path(from, to)` | Reachability query. |
| `Olog::shortest_directed_path(from, to)` | Shortest path. |
| `to_dot(olog)` | Render as Graphviz DOT. |

Each operation preserves the olog's categorical structure (composition, identity).

## How olog arrows compose

The arrows of an olog compose. If `voice kick` plays on `bus drums` and
`bus drums` routes to `send room`, their composition is an arrow from
`voice kick` to `send room`.

Find everything routed to `send room` by querying for arrows whose
codomain is `send room`. The results include arrows obtained by
composition.

The transitive closure operation makes the derived arrows explicit; the implicit / minimal olog leaves them latent. The difference is a memory / compute trade-off (transitive closure can be quadratic).

## Olog queries in the CLI

```text
neume olog                              # list every concept name in the workspace olog
neume olog dot                          # emit Graphviz DOT for the workspace olog
neume olog dot --root voice_kick        # the olog rooted at "voice kick"
neume olog path --from voice_kick --to send_room
neume olog concepts --architecture
neume olog architecture-path realization-to-correspondence
```

For per-revision olog (the program's olog at a specific history revision):

```text
neume history olog --dir .neume-history/ --rev REV --format dot
neume history olog --dir .neume-history/ --union --format concepts
```

The `--union` flag emits the olog union across every revision in the history.

## Queries and diagrams

Query the olog from the CLI, render its relationships, or inspect a
particular revision.

- **Code review**: a reviewer reads the olog DOT to see the architectural shape of a change. Did the rename break a route? Is there now a path from a voice to a send that should not exist? The visual graph answers in seconds.
- **Live-set planning**: in a long set with many tracks, the olog of each track shows the routing complexity at a glance. Tracks with similar olog shapes mix together cleanly; tracks with disparate ologs need bridging effects.
- **Pedagogy**: handing a beginner a piece's olog (alongside the source) gives them a structural map of "this piece routes everything through three sends" or "this piece has 18 voices on one bus".

## Implementation map

| Concept | Source |
| --- | --- |
| `Olog`, `OlogError` | [`crates/neume-olog/src/lib.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-olog/src/lib.rs) |
| `architecture_olog`, `ArchitectureQuery` | [`crates/neume-olog/src/architecture.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-olog/src/architecture.rs) |
| Concrete structural queries | [`crates/neume-olog/src/instance.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-olog/src/instance.rs) |
| `from_theory`, `from_schema` | same file |
| `union`, `intersect`, `rooted_at`, `reverse`, `transitive_closure` | same file |
| `to_dot` | same file |
| Per-history olog | [`crates/neume-history/src/lib.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-history/src/lib.rs) (`olog_at`, `olog_of_all_revisions`) |
| Workspace-olog CLI | [`crates/neume-cli/src/olog.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-cli/src/olog.rs) |

## See also

- [Reference: CLI (`olog`)](../reference/cli.md)
- [Explanation: composition history](./composition-history.md) for the per-revision olog workflow.
- [Explanation: semantics: domains](./semantics/02-domains.md) for the categorical foundation.
- @spivak2012olog for the original olog paper.
