# Realization: feasibility, preference, and materialization

Realization chooses concrete musical structure from an abstract request.
A materializer later prepares the selected structure for scheduling.

`neume-realize` implements the bounded sequence below.

```mermaid
flowchart LR
    A["Prescriptive analysis"] --> Q["Immutable realization request"]
    T["Typed transform"] --> Q
    C["Instrument and ensemble capabilities"] --> Q
    H["Hard constraints"] --> Q
    P["Soft policy, seed, and anchors"] --> Q
    Q --> G["Registered bounded candidate generators"]
    G --> F["Hard feasibility"]
    F --> O["Exact global path optimization"]
    O --> S["Selected candidates and search evidence"]
    S --> R["Fully traced realization results"]
    R --> M["Registered materializer"]
    M --> E["One provenance-complete event/control plan"]
```

Packages still have to supply the musical vocabulary, candidates, predicates,
costs, and materializer for their models. The generic engine does not pretend
that one Western voicing policy, tuning, or instrument layout is universal.

## Separate the questions

“Voice this progression for this ensemble” contains several different
questions:

1. What concrete structures are candidates?
2. Which candidates are impossible?
3. Among possible candidates, which are preferable?
4. How do choices across the whole progression interact?
5. Which concrete entity came from which abstract entity?
6. How do the chosen entities become timed backend events and controls?

Collapsing these into one callback makes it easy to disguise impossibility as
a large cost, optimize each moment greedily, or lose provenance at the final
event list. Neume gives each stage its own validated carrier.

## A request is a reproducible specification

`RealizationRequest` pairs a selected `AnalysisRealizationRequest` with a
`RealizationRequestSpec`. The specification contains:

- the explicit abstract `MusicalDiagram`;
- the target model;
- named ensemble and instrument capabilities;
- a typed `TransformTerm`;
- separate hard constraints and soft policy terms;
- a hierarchical deterministic seed path;
- stable identity anchors; and
- structural provenance.

Construction checks that the analysis refers to the abstract diagram and
that anchors name existing abstract entities. The request identity includes
all semantic fields, so changes to material, target, capabilities,
transform, policy, seed, or anchors produce a new identity.

`structural_diff` reports these edits at their own level. Constructing a
request records intent; it does not perform search.

## Candidate generation is bounded and registered

A `CandidateGenerator` receives the complete request, its progression
position, and the preceding generated layer. It returns:

- concrete `MusicalDiagram` candidates;
- an abstract-to-concrete `CorrespondenceRecord` for each candidate;
- concrete role/resource assignments;
- instrument demands;
- explicit cardinality events;
- candidate diagnostic evidence; and
- concrete-to-concrete correspondences for adjacent layers.

`CandidateGeneratorRegistry` resolves generators by stable name and enforces
each declared finite bound. Generation is deterministic under the request's
seed path. A bounded generator can be exhaustive for its declared carrier, but
the engine does not infer that it enumerates every musically possible
realization.

## Hard constraint evaluation

Hard evaluators and soft evaluators live in different registries.

A hard failure produces `ConstraintViolation` evidence and removes the
candidate before scoring. Built-in capability checks reject, among other
things:

- a sounding coordinate outside the named instrument range;
- an unsupported physical position or fingering coordinate;
- unavailable continuous or per-entity tuning control;
- excess polyphony or divisi;
- an unsupported discrete/continuous output mode; and
- failure to preserve a required identity anchor.

`RuleSetConstraintAdapter` reuses the existing `neume-constraint::RuleSet`
abstraction through an explicit structural projection. The admissible-lift
adapter likewise reuses the category-level lift boundary. Neither path creates
a parallel anonymous predicate system.

A `RejectedCandidate` carries the exact rule/entity violations. It never
stores a finite penalty suggesting that an impossible candidate could still
win.

## Soft policy ranks feasible paths

`SoftPolicyTerm` has a stable package-defined kind, an exact non-negative
rational weight, and typed parameters. `SoftPolicyRegistry` evaluates only
feasible candidates and transitions. Named costs retain their unweighted
quantity, weight, and exact weighted value.

Thus:

\[
\text{feasible candidate} \longrightarrow \text{finite exact soft cost},
\]

while

\[
\text{hard violation} \longrightarrow \text{unreachable}.
\]

Deterministic equal-cost ordering uses declared policy tie values and the
request seed. It is evidence, not hidden iteration order.

## Global choice is exact within the finite graph

`RealizationEngine::realize` runs dynamic programming across all feasible
candidate layers. It caches exact transition costs and compares complete
paths, so a locally cheap choice cannot force an expensive continuation
without that future cost being counted.

The tests compare the selected path with exhaustive brute force on small
fixtures and include a case where greedy selection loses. They also cover
ties, unreachable states, anchors, entries, exits, splits, merges, omissions,
doublings, tonal material, ratio-labelled material, and non-pitched material.

The selected path is globally optimal in the finite graph produced by
the registered generators and evaluators. Any choice outside that graph
is outside the optimization.

`RealizationSearchResult` retains:

- selected candidates in progression order;
- chosen concrete transition correspondences;
- exact local and global named costs;
- the selected-path derivation;
- all hard-rejected candidates;
- generation, feasibility, transition-cache, and domination counts; and
- deterministic tie-break diagnostics.

## Correspondence preserves identity through cardinality change

A candidate stores a labelled finite relation between abstract and
concrete entities. The relation can represent any of these branches.

- one-to-one continuation;
- one-to-many split or doubling;
- many-to-one merge;
- a target entry with no predecessor;
- a source exit or omission with no successor.

Stable anchors require a particular abstract-to-concrete branch.
Instrument demands and assignments name concrete entity IDs.

For one selected position, `RealizationSearchResult::finalize` constructs the
fully validated `RealizationResult` accepted by materializers. It creates a
stable transform trace and derivation node, derives one entity trace from the
selected correspondence for every concrete entity, retains assignments and
tie evidence, and re-runs the result's referential-integrity checks.

## Live realization shares the existing anytime substrate

`neume-solve` owns the generic `AnytimeControl`/`AnytimeWorker` publication
substrate: immutable `ArcSwap` state, monotone freeze and observation atomics,
and a worker command channel. Both the finite-domain anytime solver and
generalized realization use this same abstraction.

`LiveRealizer` runs exact bounded realization only on its worker. The audio
side performs bounded atomic observation and an immutable `Arc` load; it does
not resolve packages, decode schemas, generate candidates, evaluate policies,
or search.

As playback commits a prefix, the worker:

1. records the selected and entity identities behind the freeze boundary;
2. slides its finite window forward;
3. searches only the next bounded future horizon; and
4. rejects edits or seeks that cross the committed prefix.

Future edits can change an incumbent without changing committed identities.
The tests exercise multiple positions, a future-only replacement, two window
slides, stable committed IDs, and worker-only cost evaluation.

## Materialization is the only backend-event boundary

A registered `Materializer<E>` accepts a validated `RealizationResult` and
returns a draft containing:

- one generic `Pattern<E>`;
- zero or more exact continuous/piecewise `ControlSignal` values; and
- a structural provenance row for every event and control.

`MaterializationPlan::new` rejects missing, duplicate, out-of-range, or stale
provenance. Each row retains:

- all abstract source entity IDs;
- the concrete entity ID;
- transform-step, correspondence, and derivation IDs;
- request and result IDs;
- materializer decisions; and
- an exact materializer-supplied output fingerprint.

Plan identity includes the canonical event payload and the materializer
fingerprint. Changing an event payload changes the identity even when the
timing and materializer fingerprint stay the same.

`MaterializationPlanCodec<E>` encodes the selected result, event pattern,
controls, output fingerprints, and provenance under the strict
`materialization_plan_schema`. Decode validates the event sort, realization
evidence, complete output coverage, and content-derived plan identity. It
does not invoke search or a materializer.

`decode_shared` wraps the decoded plan in one reference-counted handle.
Playback, offline rendering, export, highlighting, and history all clone that
same handle through `MaterializationUse`; they do not independently
reconstruct events and risk identity drift.

## Implementation and test scope

Implemented and tested:

- complete immutable request and result carriers;
- strict instrument/ensemble feasibility;
- bounded registered candidate generation;
- separate hard and soft registries;
- exact finite global path optimization with a brute-force oracle;
- correspondence-aware changing cardinality and anchors;
- deterministic selected-path, rejection, cost, and search evidence;
- shared-substrate live publication with a stable committed prefix;
- selected-candidate finalization into traced results;
- provenance-complete event/control materialization; and
- strict Panproto schemas and round trips for requests, policies,
  correspondences, derivations, traces, rejections, and finalized results.

The package/language integration is now concrete:

- tonal, serial, spectral, modal, cyclic, SATB, and counterpoint slices
  register typed constructors, transforms, constraints, policies, or
  materializers according to their declared scope;
- DSL elaboration resolves package-qualified structure and immutable
  realization plans;
- the generic scheduler consumes finalized materialization plans; and
- repository compositions use package-owned structural construction.

This does not claim that every package supports every target. Applicability
and missing-realizer diagnostics remain part of the package contract.

## See also

- [Analysis is not material](./analysis-and-material.md)
- [Transform classes and free typed terms](./typed-transform-terms.md)
- [Correspondence and changing cardinality](./correspondences-and-cardinality.md)
- [Scheduling and real-time safety](./scheduling-and-rt-safety.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
