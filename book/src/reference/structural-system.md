# Generalized structural system

Neume defines the structure of diagrams, transformations, and realization
requests. Packages supply the vocabulary and musical rules for those
structures.
[Build and realize structure with a package](../how-to/use-structural-packages.md).

## Phase map

| Phase | Input | Output | Owning crate |
| --- | --- | --- | --- |
| Parse | `.neu` text | `Program` | `neume-dsl` |
| Elaborate | `Program`, `RegistrySnapshot` | typed `ExpandedProgram` and diagnostics | `neume-dsl` |
| Denote | `Program` | Panproto `Schema` | `neume-dsl` |
| Transform | `TransformTerm`, structural values | transformed structure and `TransformTraceStep` | `neume-transform` |
| Realize | analysis request, material, model, capabilities, policy | `RealizationResult` | `neume-realize` |
| Materialize | `RealizationResult` | event `Pattern`, controls, output provenance | `neume-realize` |
| Schedule | materialization plans and ordinary voices | `Schedule` | `neume-dsl` |
| Export | schedule | MIDI, MusicXML, Lilypond, RPP, or audio | `neume-output`, `neume-cli` |
| Inspect | structural JSON | stable textual or graph views | `neume-cli`, `neume-olog` |

Parsing recognizes the language's syntax. Elaboration resolves package
vocabulary such as chord symbols, pitch-class sets, ratios, and modal
routes by stable component key. Realization chooses concrete material.

## Stable identities

The following identity newtypes are exported by `neume-structure`:

| Identity | Names |
| --- | --- |
| `TheoryId` | a theory |
| `ModelId` | one model of a theory |
| `ContextId` | a complete musical context |
| `DiagramId` | a structural diagram |
| `EntityId` | an entity in a diagram |
| `RelationId` | a relation in a diagram |
| `RegionId` | selected support inside a diagram |
| `AnalysisId` | an analysis in an overlay |
| `TransformStepId` | one typed transform application |
| `RealizationId` | a request, result, or materialization plan |
| `CorrespondenceId` | an abstract-to-concrete correspondence |
| `DerivationNodeId` | a node in a realization derivation |

IDs derive from canonical semantic content and parent identities. Collection
position and source formatting are not identity inputs. Any serialized value
whose stored ID disagrees with its recomputed ID is invalid.

## Context

`MusicalContext` selects the interpretation environment for a diagram.
Construct it with `MusicalContext::builder` and provide:

| Field | Type | Meaning |
| --- | --- | --- |
| theory | `TheoryRef` | stable theory key and version |
| model | `ModelRef` | selected model and its context requirements |
| temporal context | `TemporalContext` | metered, cyclic, free, or live time |
| seed path | `DeterministicSeedPath` | reproducible source of stochastic identity |
| tuning | `TuningReference` | named, equal-division, ratio, or frequency tuning |
| ensemble | `EnsembleCapabilities` | available instruments and output capabilities |
| analysis frame | `AnalysisFrameRef` | optional interpretive frame |
| package | `PackageRef` | optional selected package |

A model declares `ModelContextRequirements`; context construction rejects a
missing required field. An unused context coordinate remains explicit and
does not acquire a package-specific default in the universal carrier.

### Temporal variants

| Variant | Use |
| --- | --- |
| `TemporalContext::Meter` | positions on a metrical grid |
| `TemporalContext::Cycle` | a pointed, grouped repeating cycle |
| `TemporalContext::Free` | ordered material without a fixed metrical grid |
| `TemporalContext::LiveHorizon` | a bounded moving realization horizon |

### Tuning variants

| Variant | Carrier |
| --- | --- |
| equal division | `EqualDivisionTuning` |
| exact ratios | `RatioTuning` and `TuningRatio` |
| explicit frequencies | `FrequencyTuning` and `Frequency` |
| named external tuning | `NamedTuningRef` |

Declare twelve-tone divisions or MIDI pitch coordinates in the models
that use them.

## Diagrams, entities, relations, and regions

`MusicalDiagram` is an immutable, context-bound `DiagramCarrier`. Use
`MusicalDiagram::builder` to add:

- `Entity`, identified by a stable `EntityKey` and open `EntityKind`;
- `Relation`, identified by a stable `RelationKey` and open `RelationKind`;
- `RelationEndpoint`, which connects a relation to an entity;
- `ExtensionPayload`, which stores canonically ordered package fields.

An extension payload accepts structural values only: Boolean, signed integer,
unsigned count, positive reduced ratio, validated text, stable symbol,
heterogeneous sequence, and nested record. Stable extension keys are
validated and records are canonically ordered.

`MusicalRegion` selects entities and relations plus one support shape:

| Support | Carrier | Constraint |
| --- | --- | --- |
| point | `Ticks` | one absolute tick |
| finite interval | `FiniteInterval` | non-empty ordered integer bounds |
| disjoint intervals | `DisjointSupport` | ordered, non-overlapping intervals |
| cyclic | `CyclicSupport` | support relative to an explicit cycle |
| hierarchy | `HierarchyNode` | a node in a nested structural hierarchy |
| live | `LiveHorizon` | bounded moving support |

Region construction rejects references to entities or relations outside its
diagram.

## Analyses

An `AnalysisOverlay` attaches zero or more `Analysis` values to a region
without replacing the material. Each analysis carries:

| Field | Type |
| --- | --- |
| frame | `AnalysisFrameRef` |
| kind | open `AnalysisKind` |
| payload | `ExtensionPayload` |
| provenance | `AnalysisProvenance` |
| authority | `Authored`, `Editorial`, `Inferred`, `Hypothesized`, or `PackageDefined` |
| status | `Descriptive`, `Prescriptive`, or `Generated` |

Only an explicitly selected prescriptive analysis produces an
`AnalysisRealizationRequest`. Competing descriptive or alternative analyses
may coexist over the same region.

## Package contract

`PackageContract` is the complete declarative surface of one package:

| Field | Required content |
| --- | --- |
| `id`, `version`, `summary` | canonical package identity and purpose |
| `dependencies` | exact package dependencies |
| `theory_dependencies` | theory keys and their exact providers |
| `model_dependencies` | model keys, providers, and required capabilities |
| `vocabulary.object_sorts` | globally stable sort keys and descriptions |
| component lists | constructors, notation, transforms, analyses, constraints, policies, realizers, diagnostics |
| `model_evidence` | fingerprints of successfully checked models |
| `provenance` | authors, attribution, and sources |
| `documentation` | overview, tutorial, and reference entry points |
| `modeling_limits` | explicit boundaries of the representation |

`PackageDefinition` pairs that contract with implementations and sealed
categorical evidence. `PackageRegistry::register` validates the entire
definition atomically on the control thread. A successful registration
returns an immutable `RegistrySnapshot`; a failed registration changes
nothing.

### Object sorts

An `ObjectSort` consists of:

- `key: StableKey`, globally unique across the registry;
- `description: String`, non-empty human-readable semantics.

Components may consume or produce local sorts and sorts from exact declared
dependencies. A component cannot mention an undeclared or transitive-only
sort.

### Component kinds

These are the complete `ComponentKind` values:

| Stable projection name | Rust variant | Contract |
| --- | --- | --- |
| `constructor` | `Constructor` | construct a value of a declared sort |
| `notation` | `Notation` | parse or render a package representation |
| `typed_transform` | `TypedTransform` | map a declared source sort to a target sort |
| `analysis` | `Analysis` | derive an observation without replacing material |
| `constraint` | `Constraint` | reject inadmissible candidates |
| `policy` | `Policy` | rank admissible candidates |
| `realizer` | `Realizer` | lower abstract material to a result sort |
| `diagnostic` | `Diagnostic` | explain a package-specific condition |

Every `ComponentContract` has a stable key, kind, optional input and output
sorts, required and provided capabilities, typed parameters, and a non-empty
summary. Every declared component requires exactly one implementation, and
every installed implementation requires a declaration.

### Component parameters and completion

`ComponentParameter` is the registry-owned source of truth for editor and TUI
completion:

| Field | Type | Meaning |
| --- | --- | --- |
| `key` | `StableKey` | name used in a structured component request |
| `value_kind` | `ParameterValueKind` | Boolean, integer, text, or one package-declared sort |
| `required` | Boolean | whether omission is invalid |
| `summary` | string | non-empty composer-facing constraint and purpose |

`completion_items(snapshot, query)` filters these contracts by the active
packages and inferred input sort. An exactly applicable component is labeled
`Applicable`; a component requiring a registered sort bridge is retained but
labeled `RequiresBridge`. Components outside the active package set are not
suggested.

### Registry ordering and lookup

- packages and components are stored in canonical key order;
- exact package versions are required;
- dependencies must be registered before dependants;
- duplicate package, sort, component, dependency, capability, implementation,
  or evidence keys are rejected;
- `RegistrySnapshot::package` looks up a contract by `PackageId`;
- `RegistrySnapshot::component` looks up a component by `StableKey`;
- `RegistrySnapshot::invoke` dispatches through `ComponentRequest` and
  `PackageValue`;
- `RegistrySnapshot::projection` returns an implementation-free canonical
  record suitable for Panproto and olog views.

## Typed transforms

`TransformTerm` is the universal typed transformation language. Its signature
contains a source `TransformSort`, a target sort, and one `TransformClass`:

| Class | Meaning |
| --- | --- |
| `TotalDeterministicPure` | total function, deterministic and effect-free |
| `Partial` | deterministic operation that may reject an input |
| `Relational` | zero, one, or many valid outputs |
| `Optimizing` | selects by an explicit objective |
| `Stochastic` | consumes deterministic random state |
| `Interactive` | requires live input or intervention |
| `Continuous` | acts over continuous time |

Terms include identities, package primitives, sequential composition,
parallel/product composition, choice, iteration, structural substitution, and
focus through a registered optic. Constructors reject ill-typed composition.
`TransformTraceStep` records the exact term, package, source entities, target
entities, and package decisions used by one application.

The MIDI-pattern transform registry is a concrete event-level subsystem. Its
one-way functions are not substitutes for typed structural transforms or
realization.

## Realization policy

`RealizationPolicy` has exactly three fields:

| Field | Element type | Semantics |
| --- | --- | --- |
| hard constraints | `HardConstraint` | violation makes a candidate unreachable |
| soft terms | `SoftPolicyTerm` | weighted cost; never changes feasibility |
| tie-break order | `SoftPolicyKind` | deterministic precedence among equal-cost candidates |

A `HardConstraint` contains an open stable kind and an extension payload.
A `SoftPolicyTerm` contains an open stable kind, a non-negative exact rational
weight, and an extension payload. Construction sorts terms by kind and rejects
duplicate kinds. Every tie-break key must name a configured soft term.

`RealizationRequestSpec` contains:

- the abstract `MusicalDiagram`;
- the target `ModelRef`;
- available `EnsembleCapabilities`;
- the typed `TransformTerm`;
- the complete `RealizationPolicy`;
- a deterministic seed path;
- optional abstract-to-concrete identity anchors;
- structural provenance.

`RealizationRequest::new` pairs the spec with one selected prescriptive
analysis. It rejects a diagram mismatch, duplicate anchor, or anchor whose
abstract entity is absent.

## Search result and materialization

`RealizationEngine` uses four open registries:

| Registry | Extension trait | Role |
| --- | --- | --- |
| candidate generators | `CandidateGenerator` | enumerate bounded concrete candidates and transitions |
| hard constraints | `HardConstraintEvaluator` | return structured violations |
| soft policies | `SoftPolicyEvaluator` | return exact named costs |
| materializers | `Materializer<E>` | produce events, controls, and output provenance |

Search applies hard constraints before soft costs. Exact path weights preserve
infeasibility, the reachable empty path, and rational cost without floating
point tie drift.

`RealizationResult` retains:

- the request and context identities;
- the concrete diagram;
- complete abstract-to-concrete `CorrespondenceRecord`;
- exact total cost;
- derivation steps and transform trace identities;
- concrete entity traces back to abstract sources;
- assignments;
- tie-break diagnostics;
- structural provenance.

`MaterializationPlan<E>` retains the result identity, `Pattern<E>`, control
signals, and one `OutputProvenance` record per materialized output. Output
provenance points back to abstract entities, concrete entity, transform step,
correspondence, derivation node, request, and result.

`materialization_plan_schema` declares the strict, ordered, recursive, nominal
Panproto carrier. `MaterializationPlanCodec<E>` stores the complete selected
`RealizationResult`, concrete event payloads, controls, output fingerprints,
and provenance. Decoding revalidates all evidence and derives the plan
identity again without invoking candidate generation, search, or a
materializer. `decode_shared` returns a `SharedMaterializationPlan<E>`, whose
usage handles all point to the same immutable plan for playback, offline
rendering, export, highlighting, and history.

Plan identity includes canonical bytes for every concrete event payload as
well as the materializer-supplied output fingerprint. An event payload change
therefore changes identity even when its start and duration do not.

## Panproto schemas

`neume-panproto` is the single interchange boundary for identities,
contexts, diagrams, regions, analyses, typed transforms, realization
evidence, and package contracts. `neume-core` defines Panproto schemas and migrations for concrete
events and timelines. `neume-dsl` uses Panproto to denote programs, and
history, foreign-language, effect, and olog code use their own interfaces.
These operations run on the control side. The audio callback works with
native semantic and materialized values.

| Family | Protocol/schema constructors | Native coverage |
| --- | --- | --- |
| identity | `identity_protocol`, `identity_schema` | all structural ID kinds |
| context | `context_protocol`, `context_schema` | references, tuning, time, seed, ensemble, context |
| diagram | `diagram_protocol`, `diagram_schema` | extension values, scope, entities, relations, diagram |
| region | `region_protocol`, `region_schema` | interval, disjoint, cyclic, hierarchy, live support |
| analysis | `analysis_protocol`, `analysis_schema` | specifications, provenance, overlays, realization selection |
| transform | `transform_protocol`, `transform_schema` | sorts, signatures, terms, trace steps |
| realization | `realization_protocol`, `realization_schema` | policies, provenance, correspondence, derivation, diagnostics |
| package | `package_protocol`, `package_schema` | registry, package, model, component projections |

Each family exports `encode_*`, `decode_*`, and `validate_*_schema`
functions. `StructuralRoundTripHarness` inventories all eight families and
rejects unknown or malformed schema shapes. Extensions are preserved only
where the family's declared unknown-extension behavior permits them.

Two ownership-specific carriers sit beside that generalized harness.
`neume-dsl` owns `elaborated_program_schema` and
`ElaboratedProgramCodec`; `neume-realize` owns
`materialization_plan_schema` and `MaterializationPlanCodec<E>`.

## DSL type forms

Elaboration reports one `DslType`:

| Form | Display |
| --- | --- |
| unknown | `_` |
| unit, Boolean, integer, text, symbol | `Unit`, `Bool`, `Integer`, `String`, `Symbol` |
| type variable | its declared name |
| homogeneous list | `List[T]` |
| tuple | `(A, B, ...)` |
| open record | `{field: T, ...}` |
| package sort | `package.id::sort.key` |
| transform | `Transform[A, B]` |
| constraint | `Constraint[A]` |
| policy | `Policy[A]` |
| realizer | `Realizer[A, B]` |
| realization request | `RealizationRequest[A, B]` |
| function | `(A, B, ...) -> R` |

An expanded component identity is printed as
`package.id@MAJOR.MINOR.PATCH::component.key` and records selected theory and
model dependencies.

## Diagnostics

Diagnostics are phase-specific and structured:

| Source | Shape | Typical causes |
| --- | --- | --- |
| parser | parse error with source range | invalid grammar or removed syntax |
| elaborator | `CompileDiagnostic` | unknown package/component, sort mismatch, missing argument, inapplicable transform |
| package registry | `PackageRegistryError` | dependency, sort, capability, evidence, declaration, or implementation violation |
| realization | `RealizationError` | invalid policy, request mismatch, missing identity, inconsistent correspondence or derivation |
| candidate rejection | `ConstraintViolation`, `RejectedCandidate` | hard infeasibility with entity-scoped evidence |
| tie resolution | `TieBreakDiagnostic` | equal-cost comparison and selected outcome |
| materialization | `MaterializationError` | missing materializer or invalid/incomplete output provenance |
| scheduler | `ScheduleError` | missing materialization, invalid event-level expression, routing, timing, or transform error |

Package diagnostics must use stable component keys and should report the
package's own vocabulary. Universal errors report structural facts and do not
reinterpret a value as a chord, scale, row, mode, ratio, or cycle.

## CLI inspection commands

| Command | Input or purpose |
| --- | --- |
| `neume expand FILE` | package-qualified core terms and source-to-core identities |
| `neume parse FILE` | parsed representation |
| `neume unparse FILE` | canonical source |
| `neume inspect abstract FILE` | `MusicalDiagram` JSON |
| `neume inspect analysis FILE` | analysis or overlay JSON |
| `neume inspect candidate FILE` | one generated realization candidate |
| `neume inspect provenance FILE` | complete result provenance; optionally one entity |
| `neume inspect selected-path FILE` | candidate-search result and costs |
| `neume inspect cost FILE` | exact local and global realization costs |
| `neume olog concepts --architecture` | generalized architecture concepts |
| `neume olog dot --architecture` | generalized architecture graph |
| `neume olog architecture-path RELATION` | one named architecture path |
| `neume olog query realizes ...` | concrete outputs for an abstract entity |
| `neume olog query introduced-by ...` | transform that introduced a concrete entity |
| `neume olog query competing-analyses ...` | overlapping analysis claims |
| `neume olog query doubling ...` | one-to-many realization evidence |
| `neume olog query package ...` | package attribution for an operation |
| `neume export ... --provenance DIR` | export plus composition-history provenance |

Run `neume COMMAND --help` for exact arguments. Every visible leaf command
includes an `EXAMPLES` section.

## Source of truth

The public Rust APIs are defined in:

- `crates/neume-structure/src/lib.rs`;
- `crates/neume-transform/src/lib.rs`;
- `crates/neume-package/src/lib.rs`;
- `crates/neume-realize/src/lib.rs`;
- `crates/neume-panproto/src/lib.rs`;
- `crates/neume-dsl/src/elaborate.rs`;
- `crates/neume-cli/src/inspect.rs`;
- `crates/neume-cli/src/olog.rs`.

The book test suite checks this page's component-kind and schema-family
inventories against those public registries.
