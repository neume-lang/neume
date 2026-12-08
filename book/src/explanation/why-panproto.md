# Why Panproto?

Panproto supplies schema validation, history, structural views and
migration, model checks, and graph queries. Neume converts native musical
values at those interfaces. The audio callback reads prepared events.

The workspace currently pins Panproto v0.78.0 from one upstream source.
`neume-panproto` owns the generalized structural bridges. Some subsystems
still use Panproto directly for their own protocol-facing work; the
one-boundary dependency rule remains a consolidation target.

## In plain terms

For each generalized carrier that is bridged, Neume keeps two
representations:

1. native Rust values for validated construction, traversal, and semantic
   compilation;
2. Panproto schemas and `ModelValue` projections for interchange operations
   that need generic structure.

The conversion is explicit. A `MusicalDiagram` does not become a
`ModelValue` merely because history or a view may need one later.
Typed transform declarations and traces, and realization policies, requests,
correspondences, derivations, rejections, and results now have the same
explicit projection boundary.

This separation protects both sides:

- semantic crates can provide precise Rust APIs without exposing protocol
  internals;
- Panproto tools receive complete structural data rather than opaque strings;
- malformed wire values are rejected at the boundary; and
- the audio path never has to interpret a schema graph.

## Ownership rule

The target dependency direction is:

```text
native semantic carriers -> neume-panproto -> Panproto protocols
```

`neume-panproto` owns:

- schema and protocol construction;
- encode/decode adapters;
- strict identity handling;
- unknown-extension policy;
- coverage inventory; and
- round-trip conformance tests.

The semantic crates own the meanings:

- `neume-structure`: contexts, diagrams, regions, and analyses;
- `neume-cat`: mathematical declarations and finite checkers;
- `neume-transform`: typed transform declarations and traces; and
- `neume-realize`: realization request and evidence carriers.

Runtime crates consume compiled native values. They do not evaluate arbitrary
Panproto graphs in the audio callback.

Today this ownership rule is complete across the generalized bridge families.
Several protocol-facing crates still depend directly on Panproto, so
workspace-wide dependency consolidation remains pending.

## Current bridge coverage

`StructuralRoundTripHarness` currently builds and validates canonical schema
families for:

- typed structural identities;
- context and its theory/model/package references, tuning, time, capabilities,
  and seed path;
- diagrams, entities, relations, and typed extension payloads;
- regions and every implemented support form; and
- analyses, overlays, provenance, status, and analysis realization requests;
- package and registry projections, including component signatures,
  requirements, diagnostic guidance, model dependencies, evidence
  fingerprints, sources, and modeling limits;
- typed transform sorts, signatures, expressions, terms, and traces; and
- realization policy, rejection, correspondence, request, derivation, trace,
  assignment, and result carriers.

`structural_coverage_inventory` lists public carriers as:

- round-tripped;
- intentionally represented as a leaf of an enclosing codec; or
- not yet bridged.

That inventory prevents prose from being the only account of coverage.
The current transform and realization families have no
`NotYetBridged` entries: each listed carrier is round-tripped or intentionally
represented as a checked leaf of an enclosing codec.

Owned outside the generalized harness:

- `neume-dsl::ElaboratedProgramCodec`, checked by
  `elaborated_program_schema`; and
- `neume_realize::MaterializationPlanCodec<E>`, checked by
  `materialization_plan_schema`.

These purpose-specific codecs retain their native typed carriers and verify
content-derived identity. They are not implicitly encoded as strings.

## Strict round trip

For a covered carrier, a useful round trip means more than “Serde succeeded.”
The codecs validate:

- the expected schema shape and protocol identity;
- typed identity kind;
- theory/model/context scope;
- canonical field ordering and value forms;
- references to the bound context, diagram, and region;
- recomputed semantic identities; and
- declared unknown-extension behavior.

Known typed extension fields are preserved recursively. Unknown value variants
and malformed field shapes are rejected. The decoder does not silently drop
data and call the result equivalent.

Round-trip tests establish wire fidelity for the covered carrier. They do not
prove that its mathematical operations satisfy laws or that its package
meaning is culturally adequate.

## Why not use Panproto values everywhere?

Generic values are attractive because one representation appears to solve
every integration. In practice, making them the native carrier would erase
useful guarantees:

- typed IDs could be confused at ordinary call sites;
- context validation would become repeated dynamic field lookup;
- diagram traversal would pay schema interpretation costs;
- transforms and realization evidence would lose domain-specific constructors;
- semantic crates would depend on protocol implementation details; and
- real-time code could accidentally inherit allocation and graph-walking work.

Native values preserve invariants close to their owners. The bridge pays the
conversion cost only when an interchange feature needs it.

## What structural interchange enables

### Schema-aware validation

The schema describes vertices, edges, fields, and variants independently of a
particular Rust layout. A bridge can reject a stale or malformed shape before
decoding semantic values.

### Structural history

A canonical structural projection gives history tooling identities and
relationships rather than only source lines. The `neume-history` facade
records generalized abstract structures, analyses, policies, realizations,
and manual overrides with stable semantic identities.

A schema makes structural history possible; it does not guarantee that every
merge policy is musically correct. Conflict policy and semantic validation
remain Neume responsibilities.

### Semantic routes and lenses

An alternate notation or language document can operate on structural schemas
without becoming canonical musical data. A lawful editable route must name its
capability, focus owner, complement, domain, and checked round-trip laws.

Not every exporter is a lens. MusicXML, SMF, and Scala have dedicated
structural codecs. Score, pattern, transform, tuning, routing, automation, and
harmony use distinct semantic focuses rather than one universal language view.
Their evidence keeps notation limits separate from current implementation
losses. Panproto's lens types provide machinery; the existence of a lens value
is not evidence that a particular route is lawful without tests over its
declared domain.

### Model checking

`panproto-gat` can represent a theory and check a supplied model against its
equations. Neume's category layer also provides native traits and scoped
checker adapters.

The conclusion depends on the carrier:

- a complete finite carrier can support exhaustive checking;
- a bounded or sampled carrier supplies scoped evidence; and
- an infinite carrier is not proved by a finite property test.

The model report and scope must travel with any registration claim.

### Schema evolution before release

Panproto migration tools can rewrite internal structural fixtures or history
when a schema changes. Neume has not been released, so a superseded schema is
replaced outright. The workspace does not ship permanent old-schema readers,
compatibility schemas, or source-modernization commands.

An internal rewrite is complete only when repository data uses the new schema
and the old path is deleted.

### Olog and graph queries

A Panproto schema has a graph-shaped structural reading suitable for olog
projection and generic queries. This can support questions such as which
realized entities descend from a selected analysis or which tracks share a
routing component.

The query graph can only answer relationships represented in the schema. It
cannot recover provenance that an encoder omitted.

## Interchange and materialization are different

Panproto projection may occur after elaboration, transformation, or
realization when persistence, views, or history require it.

Materialization converts a realized diagram into bounded patterns, routing,
automation, and runtime commands. It is a semantic/runtime compilation step,
not a Panproto decode.

```mermaid
flowchart LR
    N["Native checked values"] --> P["Panproto projection"]
    P --> V["Views / history / queries"]
    P --> N2["Strict decode to native values"]
    N --> M["Materialization"]
    M --> R["Bounded runtime data"]
```

The arrows to views and runtime diverge intentionally. The audio callback
receives `R`, never `P`.

## Costs

### Dependency weight

Panproto spans schemas, theories, checking, lenses, migrations, history, and
language support. Initial builds and API upgrades are therefore material
engineering costs.

### Coordinated versions

All direct consumers must use one compatible upstream revision. A version bump
is a workspace-wide coordination task, not an isolated crate edit.

### Two representations

Every bridged carrier needs:

- a schema;
- adapters;
- validation;
- identity reconstruction;
- unknown-extension policy; and
- positive and negative conformance tests.

This is intentional duplication of representation, not duplication of
semantics. The native type remains authoritative for in-process behavior; the
wire form remains authoritative for interchange fidelity.

### Dependency consolidation

The generalized structural carriers use the centralized bridge. A smaller set
of subsystem-owned direct Panproto integrations remains and must be evaluated
individually before moving; this is dependency cleanup, not a compatibility
surface for released schemas.

## Evidence and non-claims

Current tests show that the covered structural carriers:

- round-trip through canonical schemas;
- preserve exact typed identity;
- reject cross-kind identities and tampering;
- reject malformed schema shape and noncanonical values; and
- preserve known typed extension fields under the declared policy.

They do not show that:

- a complete elaborated DSL program or event-bearing materialized plan is
  already bridged as one carrier;
- every Panproto consumer has moved behind `neume-panproto`;
- every alternate language view is a lawful lens;
- every history merge is musically desirable;
- transform or realization evaluation obeys laws merely because its carriers
  round-trip; or
- protocol validation proves cultural claims.

## See also

- [Theory-indexed musical structure](./generalized-musical-structure.md)
- [Theory-indexed diagrams and explicit context](./theory-indexed-diagrams.md)
- [Foreign-language bridges as lenses](./foreign-bridges.md)
- [Composition history and merge](./composition-history.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
