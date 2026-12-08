# Theory-indexed musical structure

A voice answers to the theory chosen for the score. One package can
interpret spelling-aware tonal sonorities, another can work with frequency
ratios, and a third can model rhythmic roles in a cycle. Each package uses
the same structural representation and supplies its own musical sorts
and operations.

## In plain terms

The central value is a **musical diagram**: a finite collection of typed
entities and typed relationships interpreted under an explicit theory, model,
and context.

Each package chooses the entities it needs. Examples include the
following.

- a pitch with an enharmonic spelling;
- a pitch class in an arbitrary equal division;
- a frequency ratio;
- an attack role inside a rhythmic cycle;
- a phrase pole or directional gesture;
- an instrumental role with no pitch at all.

The theory and model specify which entity and relation sorts exist. The
context supplies the tuning, temporal frame, ensemble capabilities,
analysis frame, package selection, and seed required by that model.

Transforming a diagram and making it sound are separate operations:

1. an **analysis** describes or prescribes a reading of material;
2. a **transformation** changes abstract structure;
3. a **realization** chooses concrete entities that satisfy hard constraints
   and optimize a named policy;
4. a **materializer** is the sole boundary that emits scheduled backend
   events.

A smooth keyboard voicing, a serial inversion, a ratio realization, and
an ensemble interlock reach the scheduler through the same materialization
interface.

## The semantic pipeline

```mermaid
flowchart LR
    S["Source values"] --> E["Elaboration"]
    P["Selected packages"] --> E
    E --> D["Theory-indexed diagram"]
    D --> T["Typed transform term"]
    T --> R["Realization request"]
    C["Context, constraints, policy"] --> R
    R --> X["Realized diagram and correspondence"]
    X --> M["Materialization plan"]
    M --> Q["Pattern and scheduled events"]
    D -.-> A["Analyses"]
    A -.-> R
    D -.-> H["Structural history and views"]
    T -.-> H
    X -.-> H
```

Elaboration resolves names to their package, theory, model, and operation
identities. Prepared events retain the provenance needed to trace them
back to their abstract source.

Packages register notation, constructors, transformations, analyses,
constraints, policies, realizers, diagnostics, and documentation. A
shared scheduler consumes the material they produce.

## Deep dives

- [Theory-indexed diagrams and explicit context](./theory-indexed-diagrams.md)
  covers implemented scopes, entities, relations, regions, and identity.
- [Analysis is not material](./analysis-and-material.md) explains overlays,
  status, provenance, and the explicit transition from prescription to a
  realization request.
- [Transform classes and free typed terms](./typed-transform-terms.md) explains
  qualified sorts, conservative profiles, generic term syntax, and registered
  evaluation.
- [Correspondence and changing cardinality](./correspondences-and-cardinality.md)
  explains relations, entries, exits, splits, merges, and composition.
- [Realization: feasibility, preference, and materialization](./realization-boundary.md)
  separates requests, candidate search, chosen evidence, and runtime
  compilation.
- [Verification scopes and claim boundaries](./verification-limits.md)
  distinguishes structural, behavioral, mathematical, integration, and
  cultural claims.

[Why Panproto?](./why-panproto.md) explains the interchange ownership boundary
without treating Panproto values as the native semantic carrier.

## Theory, model, and context

### Theory: what operations and laws exist?

A theory names sorts and operations and states the laws expected of them. A
theory may describe a category, a group action, a cyclic hierarchy, an
ensemble operad, or another algebra relevant to a package.

A model interprets those rules for a particular carrier.

### Model: what do those operations mean here?

A model supplies carriers and operations for a theory. Twelve-tone pitch
classes and nineteen-tone pitch classes may model the same group-action
theory with different carriers. A model also declares the context fields and
capabilities it requires, permits, or forbids.

Registration checks the claims the model actually makes. A finite carrier can
be checked exhaustively. An infinite or sample-based carrier must state the
boundary of its evidence rather than presenting sampled tests as a proof.

### Context: what interpretation is active?

`MusicalContext` records the choices that should never be guessed from a bus
name, MIDI channel, preset, filename, or notation view. It can contain:

- a tuning reference: exact ratios, arbitrary frequencies, arbitrary EDO, a
  named tuning, or explicitly no pitch;
- a temporal context: meter, cycle, free time, or a bounded/open live horizon;
- ensemble capabilities;
- an analysis frame;
- the selected package;
- a hierarchical deterministic seed path.

A model validates the context before evaluation. Missing, forbidden, and
incompatible fields produce typed diagnostics. A non-pitched model can require
the absence of tuning just as a microtonal model can require a compatible one.

## Stable entity identity

Every important semantic object has a typed identity: theories, models,
contexts, diagrams, entities, relations, regions, analyses, transform steps,
realizations, correspondences, and derivation nodes.

An identity is derived from:

- a versioned domain describing the kind of object;
- canonical semantic fields;
- the stable parent identity when the object is derived.

It is not derived from a vector index, display text, source-line number, or
insertion order. Consequently, formatting a source file or inserting an
unrelated sibling does not rename unaffected semantic nodes.

The Panproto wire representation carries both the exact digest and a closed
kind tag. Decoding an entity ID as a region ID is an error even though both use
the same digest width. Materialization derives separate note-on and note-off
identities from an abstract entity before scheduling. The real-time scheduler
only copies that fixed-size provenance; it does not hash, build schemas,
search, or allocate in the preallocated dispatch path.

## Regions and their support

A chord symbol commonly denotes simultaneous pitches, but musical structure
often occupies a richer span:

- a strummed sonority has related attacks at different instants;
- an arpeggio unfolds one aggregate through time;
- a drone persists across several phrases;
- a rhythmic cycle repeats while its internal density changes;
- a spectral process changes continuously;
- a live process has a committed prefix and an open future horizon.

A **musical region** therefore supports points, intervals, cycles, hierarchy
nodes, and open live horizons. Analyses and transforms refer to regions rather
than assuming one onset. Restriction and composition preserve the declared
support.

This lets two analyses discuss the same sounding material without owning it.
Removing an analysis does not delete events. Realizing a prescriptive analysis
creates a new derivation edge; it does not silently mutate the analysis into
material.

## Transformations are typed terms

A transformation records source and target sorts, required context and
capabilities, and its evaluation class. The common classes are:

- **pure**: deterministic and total;
- **partial**: may reject an input with a typed reason;
- **relational**: produces alternatives rather than one answer;
- **optimizing**: requires an objective or policy;
- **stochastic**: requires a stable seed;
- **interactive**: requires a live handler;
- **continuous**: evolves over a region rather than returning one discrete
  replacement.

Terms compose sequentially and in parallel and may focus on a region, layer,
analysis, role, entity set, or theory-specific selection. Focus is a structural
optic: unselected material is a complement that must survive the edit.

Identity and sequential composition are structurally validated by the term
constructors. A term is a category arrow only when its signature carries a
resolved registered category declaration with the relevant scoped law
evidence. Even then, the category laws do not make the operation invertible,
pure, or optimizable. Those are separate claims with separate interfaces.

## Projection is explicit and law checked

An abstract structure and one of its concrete realizations live in different
categories. Neume connects them with an explicit projection functor

\[
P : \mathcal{C}_{\mathrm{concrete}} \longrightarrow
    \mathcal{C}_{\mathrm{abstract}}.
\]

`P` maps objects and morphisms and preserves source, target, identities,
and every defined composition. The morphism map checks whether a concrete
change realizes the intended abstract transformation.

The native `ProjectionFunctor` checker takes named finite abstract and
concrete carriers and reports stable law names with indices on both
sides. When those carriers are complete, a passing check covers all their
values and compositions. With bounded or sampled carriers, it covers the
reported scope.

Projection and lifting answer different questions:

- projection asks which abstract object or morphism a concrete value
  represents;
- a chosen lift asks for an admissible concrete morphism over a particular
  abstract morphism and concrete source;
- a cartesian or cocartesian lift additionally satisfies a universal
  factorization property.

A registration that claims a fibration-like property must provide
witnesses and a finite procedural checker for existence, factorization,
and uniqueness. A later optimization step chooses a least-cost lift among
those admitted.

## Preservation is capability-specific

A realizer declares the compositional operations it supports. Each
capability has its own preservation equations.

- sequential realization preserves temporal-media composition, declared
  support, and order;
- parallel realization preserves independent combination and support;
- hierarchical realization preserves substitution in the existing ensemble
  operad;
- signal realization preserves zero, one, sum, product, and sampling.

An unfamiliar hierarchy or signal produces a diagnostic before any
renderer runs.

These checks build on a valid projection and chosen-lift foundation, but they
do not silently strengthen it. Passing binary sequential and parallel
homomorphism checks does not prove every monoidal law or an interchange law.
Passing ensemble substitution checks does not claim more symmetry than the
registered operad supplies. As elsewhere, a finite check proves only the
equations over its declared semantic and category carriers unless those
carriers are complete.

The category crate treats a region's support as an opaque observation so it
does not depend upward on structural music. An integration layer wires the
actual `RegionSupport` carrier into that interface. This preserves the crate
boundary while still checking that realization retains the support composers
declared.

## Correspondence handles changing cardinality

Traditional voice-leading APIs often assume the same number of voices on both
sides and zip two arrays. That cannot faithfully describe divisi, omission,
doubled members, disappearing layers, or an unpitched role entering a texture.

A **correspondence** relates finite typed source and target entities. It can
represent:

- continuation: one source to one target;
- split: one source to several targets;
- merge: several sources to one target;
- entry: a target with no source;
- exit: a source with no target.

Composition is defined by the selected lawful relation/span construction, not
by array position. Decorations and costs record such facts as retained
identity, registral displacement, a split policy, or an instrument change.
Fixed SATB is a constrained use of the same interface, not the universal case.

## Constraints and costs

A hard constraint admits or rejects a candidate. Only admitted candidates
receive soft costs.

Neume's weighted-path algebra represents this explicitly:

- `Unreachable` means no admissible path;
- a reachable path carries an exact vector of arbitrary-size natural costs;
- sequential composition adds cost vectors;
- a caller-selected policy orders alternatives;
- stable tie keys and canonical fallback ordering make equal-cost selection
  deterministic.

Sequential composition forms a monoid, and deterministic alternative
selection forms a commutative idempotent monoid. A policy may claim the
stronger idempotent-semiring laws only when its ordering is translation
invariant and the distributive equations pass the declared checker scope.
Having a semiring of weights does not, by itself, turn arbitrary graph data
into an enriched category.

For example, a candidate with a forbidden range or an unavailable bend
is rejected before costs are compared. Equal-cost candidates have a
stable order across runs.

## Panproto interchange

Optimized Rust values are the representation used by semantic and runtime
code. Panproto provides a structural interchange projection for the carrier
families that have bridges.

The target dependency rule is strict: `neume-panproto` owns generalized
semantic bridges into the Panproto stack. `neume-structure`,
`neume-transform`, and `neume-realize` expose ordinary Rust declarations and
values. The current generalized harness covers identities, contexts, diagrams,
regions, analyses, typed transforms, and realization policies and evidence.
Workspace dependencies route those structural projections through
`neume-panproto`; package and runtime crates consume native semantic values.

The two sides serve different jobs:

| Native semantic value | Panproto projection |
| --- | --- |
| Fast typed construction and traversal | Structural diff, merge, and query |
| Package/model validation | Theory/model checking |
| Candidate generation and realization evidence | Schema denotation and provenance |
| Materialization into events | Views and one-time prerelease rewrites |

Round-trip tests make the boundary accountable. Unknown extensions are either
preserved according to the declared protocol or rejected. They are never
silently dropped.

## Vocabulary supplied by packages

Each package supplies the musical vocabulary for its own theory.

The bundled packages expose contrasting domain vocabularies. The tonal package
offers spelling-aware sonorities, substitutions, PLR paths, and keyboard
voicing policies. The serial package distinguishes ordered series from
unordered sets. The spectral package retains exact ratio exponents and reports
approximation error. Modal packages model poles, direction, register, and
cadence without lowering a tradition to a scale walk. The cyclic package
models punctuation roles, density levels, and complementary parts without
introducing chords.

All of these packages use shared interfaces for identity, diagrams,
regions, typed transforms, correspondence, realization, provenance, and
inspection.

## Prerelease consequences

Neume is prerelease software. Repository examples move with the active
language and schema.

When a structural replacement lands:

1. repository sources and tests move to the new representation;
2. the old grammar, AST, registry, scheduler branch, and schema path are
   deleted;
3. removed forms fail instead of selecting a fallback parser;
4. a one-time internal rewrite may update development data, but normal loading
   does not promise compatibility with old prerelease schemas.

The accepted design records describe the crate boundaries and checkable
language and realization contracts. [Architecture for contributors](https://github.com/neume-lang/neume/blob/main/docs/architecture/README.md)

## See also

- [Architecture](./architecture.md)
- [Why Panproto?](./why-panproto.md)
- [Ergonomic syntax and explicit core](./ergonomic-surface.md)
- [Scheduling and real-time safety](./scheduling-and-rt-safety.md)
- [Representing musical traditions without flattening them](./representing-traditions.md)
