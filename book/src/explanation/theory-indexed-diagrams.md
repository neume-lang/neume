# Theory-indexed diagrams and explicit context

`neume-structure` defines a common representation for entities and their
relations. Each diagram is interpreted under a specific theory, model,
and context. Constructors reject values from an incompatible scope.

The compiler elaborates package-qualified `.neu` values into those
structures. The source forms are listed in the language and package
reference.

## In plain terms

Consider three statements:

- the value `3` may mean a twelve-tone pitch class;
- the value `3` may mean a step in nineteen-tone equal division;
- the value `3` may mean the third phase of a rhythmic cycle.

The integer does not decide. Its **theory**, **model**, and **context** do.
Neume therefore stores those identities in the diagram's scope instead of
guessing from a track name, MIDI channel, notation, or instrument.

A diagram is then a finite typed hypergraph:

- an **entity** is an identity-bearing node;
- a **relation** joins one or more entities through named endpoint roles;
- a package-defined payload gives each entity or relation its domain value;
- the diagram scope fixes the theory, model, and context under which those
  values are meaningful.

The universal carrier does not require pitch, chords, equal temperament, a
linear timeline, or a fixed number of voices.

## Three indices, three responsibilities

`DiagramScope` stores `TheoryId`, `ModelId`, and `ContextId`. Keeping all three
is deliberate.

| Index | Question it answers | It does not contain |
| --- | --- | --- |
| Theory | Which sorts, operations, and laws are being claimed? | A concrete carrier, tuning, or composition |
| Model | Which interpretation of that theory is selected? | One performance's ambient settings |
| Context | Which tuning, temporal frame, capabilities, analysis frame, package, and seed path apply here? | The diagram's entities and relations |

The current Rust API represents the first two selections with `TheoryRef` and
`ModelRef`. Their keys and revisions derive stable typed identities.
`MusicalContext` validates that a model belongs to the selected theory and that
required, optional, and forbidden fields are coherent.

Context validation is implemented. `ModelContextRequirements` can constrain:

- whether tuning, an analysis frame, and a selected package are required,
  optional, or forbidden;
- which temporal modes are supported; and
- which ensemble capabilities must be present or absent.

Temporal context currently has metrical, cyclic, free-time, and live-horizon
forms. Tuning can currently be equal-division, exact-ratio, explicit-frequency,
named, or absent. Those variants are implementation facts, not a claim that
they exhaust musical time or tuning.

## Why scope belongs on every structural carrier

An `Entity`, `Relation`, `MusicalDiagram`, `MusicalRegion`, and `Analysis`
retains the same scope. Constructors reject a theory, model, or context
mismatch with a typed diagnostic.

This prevents a subtle class of errors. Suppose a transform receives two
pitch-like values with equal payloads. If one belongs to a twelve-tone model
and the other to nineteen-EDO, value equality does not make them composable.
The model identities differ, so the structural operation fails before
realization.

Scope is semantic, not display metadata. Changing it changes identity.
Changing whitespace, insertion order, or an unrelated sibling does not.

## Diagram entities and relations

`MusicalDiagram` stores entities and relations in canonical identity order.
An entity has:

- a stable `EntityId`;
- a package-defined `EntityKind`;
- an `EntityKey`;
- its diagram scope; and
- an `ExtensionPayload`.

A relation has the parallel relation fields plus one or more
`RelationEndpoint` values. Each endpoint has a package-defined role and an
entity identity. Relations are hyperedges: they are not restricted to a
binary source and target.

That choice supports, without changing the carrier:

- several notes participating in one voicing relation;
- a phrase role joining a pole, approach, and cadence;
- multiple attacks belonging to one interlocking unit;
- a hierarchical parent with several children; or
- a non-pitched dependency among cues or timbral layers.

`ExtensionPayload` is typed structural extension data, not an escape hatch for
opaque source text. Its finite value forms are validated and canonicalized.
Packages still need to define the meaning and schema of their keys; the core
carrier cannot infer cultural or mathematical semantics from a field name.

## Construction establishes local invariants

`MusicalDiagramBuilder` accepts entities and relations under one scope.
Building validates that:

- every carrier has the same theory/model/context scope;
- entity and relation identities are unique;
- an identity collision cannot hide unequal semantic content;
- every relation has at least one endpoint; and
- every endpoint names an entity in the finished diagram.

The resulting `DiagramId` is derived from the scope and canonical entity and
relation identities. The builder may receive inputs in different orders
without changing the result.

These are **implementation invariants**. They show that the finite carrier is
well formed. They do not prove that a package's payload expresses a valid
chord, row, raga movement, tuning, or interlocking practice. That requires
package validation and, where appropriate, a declared model-law check.

## Regions add support without flattening it

A `MusicalRegion` selects a closed subdiagram and attaches `RegionSupport`.
Its selected relations must bring all their endpoints with them. The
implemented support forms are:

- an absolute point;
- a non-empty finite half-open interval;
- selected phases in a cycle;
- a node in a named hierarchy;
- a bounded or open live horizon; and
- a canonical union of pairwise-disjoint supports.

This is why a region is not synonymous with a time range. A cyclic phrase and
a hierarchy node can both select entities without pretending that their
support is simply “notes between tick A and tick B.”

Disjoint region composition is implemented only when disjointness can be
established. The operation canonicalizes order and grouping. It rejects
overlap or an indeterminate comparison instead of asserting a law beyond the
support forms it understands.

## Stable identity and provenance

Structural IDs wrap canonical digests in types such as `EntityId` and
`RegionId`. Each is checked against its own type and value on decode.
Changing the digest in serialized data causes decoding to fail.

Identity answers “which semantic object is this?” Provenance answers “where
did it come from?” They are related but different:

- a source span can move while semantic identity remains;
- two equal-looking generated entities can have different derivations;
- a display label can change without becoming a new theory;
- a model revision changes model identity even if many carrier values survive.

The realization layer extends this principle with transform-step,
correspondence, realization, and derivation identities.

## What is implemented

Implemented now:

- stable theory, model, package, context, diagram, entity, relation, region,
  analysis, and downstream evidence IDs;
- validated contexts and model requirements;
- finite diagrams with typed hyperedges;
- point, interval, cycle, hierarchy, live-horizon, and disjoint support;
- deterministic traversal, restriction, union, substitution, and structural
  validation; and
- strict Serde identity reconstruction.

Now integrated:

- generalized `.neu` package imports, typed values, and elaboration into these
  carriers;
- package-owned high-level constructors across the shipped target domains;
- deletion of the prerelease chord-centred source AST;
- typed transform evaluation and lawful focus over diagrams; and
- provenance-bearing materialization from realized diagrams into scheduled
  events.

The distinction still matters: the structural substrate is universal, while
each package declares which source-to-sound targets it actually supports.

## Claim boundaries

Three kinds of claim must not be collapsed:

1. **Implementation claim:** the Rust builder rejects dangling endpoints. This
   is exercised directly by tests.
2. **Mathematical claim:** a registered operation satisfies named equations.
   This needs a declared carrier and law evidence; type checking alone is not
   a proof.
3. **Cultural claim:** a package models a bounded practice adequately for a
   stated purpose. Neither a valid diagram nor an algebraic law establishes
   authenticity, completeness, authority, or pedagogical suitability.

See [Verification scopes and claim boundaries](./verification-limits.md) for
the evidence attached to each claim class.

## See also

- [Theory-indexed musical structure](./generalized-musical-structure.md)
- [Analysis is not material](./analysis-and-material.md)
- [Correspondence and changing cardinality](./correspondences-and-cardinality.md)
- [Representing musical traditions without flattening them](./representing-traditions.md)
