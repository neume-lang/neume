# Architecture

Neume compiles a `.neu` file into events that a runtime can schedule.
Consider a four-part score with a soprano melody, a bass line, and a few
open alto notes. The compiler checks the score, asks the package to fill
in those notes under the score's constraints, and records where each
note came from. The runtime dispatches the resulting events on time.

Parsing, package resolution, and search run on the *control side*.
The audio callback receives the prepared events in bounded blocks.
[Four-part counterpoint tutorial](../tutorials/18-satb-counterpoint/index.md)

## The control-side pipeline

```mermaid
flowchart LR
    S[".neu source"] --> P["Tree-sitter parse"]
    P --> A["Typed Program AST"]
    A --> E["Expansion and package elaboration"]
    K["Frozen package registry"] --> E
    E --> T["Typed structural values and transform terms"]
    T --> B["StructuralRealizationBoundary"]
    B --> R["RealizationResult"]
    R --> M["MaterializationPlan of MidiEvent"]
    M --> Q["Generic scheduler"]
    Q --> C["Traced schedule"]
    C --> L["Live session"]
    C --> O["Offline export"]
    A --> D["Panproto denotation"]
    D --> H["History and olog views"]
```

The graph shows where scheduling and structural history branch from the same
source. Follow the scheduling path to hear the realized alto part. Follow the
Panproto denotation to inspect or compare the structure of two revisions.
Note that the materialization plan and the source denotation answer
different questions. The plan can tell you which decision produced the
alto note at a given tick. The denotation can tell you which constraint
changed between revisions.

### Parse and walk

`neume-grammar` owns the tree-sitter grammar and generated parser.
`neume-dsl::walk` converts the concrete syntax tree into the typed `Program`
AST. Syntax and source spans remain available for diagnostics, formatting,
and playback highlighting.

The parser can reuse unchanged tree-sitter subtrees after an edit. Later
semantic passes currently re-evaluate the relevant program rather than
maintaining a fully incremental typed dependency graph.

### Expand and elaborate

`neume-dsl` expands modules and macros, resolves definitions, and elaborates
package-qualified values against an immutable
`neume_package::RegistrySnapshot`. Packages declare their sorts, constructors,
transforms, analyses, constraints, policies, realizers, materializers,
diagnostics, and capabilities through `PackageDefinition`.

Registry validation rejects incomplete definitions, conflicting components,
missing dependencies, stale evidence, and invalid model requirements before
scheduling. Universal crates do not switch on package names.

Package-owned notation can remain concise and tradition-specific. Elaboration
must resolve that notation to qualified identities and checked values before
it reaches the scheduler.

### Transform abstract structure

`neume-structure` supplies theory-indexed diagrams, contexts, regions,
analyses, correspondences, and stable identities. `neume-transform` supplies
typed transform terms, handlers, and derivation traces. These carriers do not
assume that every musical object is a chord, a twelve-tone pitch, a fixed
voice, or a simultaneous stack.

A package may interpret the same universal relationship differently or
introduce a package-specific sort. Transform evaluation remains separate from
realization. An ordered serial inversion, for example, is meaningful without
choosing an octave, instrument, rhythm, or playback target.

### Realize and materialize

A *realization* chooses concrete musical values for open parts of a score.
For instance, filling in the alto involves choosing several pitches that
jointly satisfy the voice-leading rules. *Materialization* turns that choice
into timed events and keeps a record of the decision behind each event.

`neume-realize` owns immutable requests, bounded candidate generation, hard
constraints, exact rational soft costs, global finite-path optimization,
correspondence evidence, derivations, and materialization plans. Packages
supply the musical candidates and policies. The engine supplies the generic
search and evidence discipline.

`StructuralRealizationBoundary` is the application injection point between an
`ExpandedProgram` and named `MaterializationPlan<MidiEvent>` values. It
receives the whole elaborated program so a package can make global decisions.
The central scheduler sees only binding names, offsets, generic MIDI patterns,
and retained immutable plans.

A materialization plan is more than an event list. Every event has structural
provenance that points back through concrete and abstract entities,
correspondences, transformations, derivations, request identity, result
identity, and materializer decisions. Playback, export, and inspection can
share that plan instead of reconstructing meaning from MIDI.

### Schedule generic events

`neume-dsl::schedule_with_realization` prepares the injected plans and merges
their generic patterns with ordinary pattern expressions. The scheduler
evaluates sequencing, parallel composition, sections, loops, bindings, typed
pattern transforms, routing metadata, and timing. It does not know tonal,
serial, spectral, modal, or cyclic vocabulary.

The traced schedule retains structural materializations beside the event
patterns. This is the intended handoff to playback, export, highlighting, and
inspection.

## Application composition

`neume-app` owns the single generic `ApplicationCompositionRoot` type.
`neume-standard` constructs that root with the repository's six package
selections, freezes a deterministic snapshot, and injects their realization
boundaries into `neume-dsl`. CLI, TUI, and LSP consume the same process-wide
standard assembly. LSP does not depend on the CLI or maintain an editor-only
package catalog.

This placement is deliberate. A reusable language crate cannot decide which
traditions, models, targets, or policies an application wants to install.
Downstream applications can construct the same root type with their own
registry identity, packages, and boundaries without editing the scheduler.
The external-package fixture exercises that path through every stage in the
package activation reference.
[Bundled and downstream package activation](../reference/package-activation.md)

## Portable semantic boundary

The `neume-app` WebAssembly fixture executes the same source and Rust
application operations as its native run. It parses and highlights
the Microhouse and Night Axis scores, both larger than 16 KiB, checks
the exact schedule and trace of a weighted voice loaded from nested
project imports, and verifies that a failed edit retains the sounding
revision. The freestanding module runs under Node with zero host imports
and leaves the first page of linear memory unchanged. [Fixture and commands](https://github.com/neume-lang/neume/tree/main/crates/neume-app#webassembly-semantic-smoke)

Native parsing keeps its wall-clock watchdog and uses a dedicated stack
for larger scores. The WebAssembly parser uses Tree-sitter's progress
callback with a 20,000-check budget and admits syntax trees up to depth
19 before the recursive AST and highlight walks. The depth limit leaves
stack space for the unoptimized walker under the default WebAssembly
linker configuration. Reaching either WebAssembly limit produces
`E_PARSE_LIMIT`. Both targets use the same generated grammar and typed
walker.

The workspace retains one Tree-sitter C runtime shared with Panproto.
The freestanding build uses the upstream Rust-backed allocator through
a compatibility patch for Tree-sitter 0.26. [Allocator provenance](https://github.com/neume-lang/neume/blob/main/vendor/tree-sitter-language/README.neume.md)

The resolver accepts either native filesystem input or a bounded project
snapshot. Native callers retain canonical realpath lookup. A portable host
supplies paths and module text before compilation, and the resolver confines
logical lookups to that snapshot. Both paths use the same iterative import
walk, including cycle detection, export filtering, and merging order.
[Import declarations](../reference/declarations.md#import--export--module)

If you're implementing a WebAssembly host, supply its project snapshot
before parsing and use the application's revision checks when committing an
edit. Audio has a separate boundary. The host prepares the resulting render
batches and supplies them to its audio processor.
[Browser render batches](./scheduling-and-rt-safety.md#browser-render-batches)

## Current package coverage

The standard registry includes tonal keyboard, SATB counterpoint,
pitch-class serial, ratio spectral, directional modal, and cyclic
interlocking packages. We can compare their fixtures at the same ten
stages. For instance, after realizing the four-part score, the test
unparses and reparses it, renders its events, then inspects the result.
The external echo fixture uses the same steps with a downstream package.
[Package fixtures and expected outputs](../reference/package-activation.md)

## Panproto and structural persistence

Panproto provides the schemas and protocols used for structural
interchange. Native structures carry the music within Neume. The workspace
pins all Panproto dependencies to the v0.78.0 Git tag so types from one
crate can cross into another.

`neume-panproto` owns strict generalized codecs for structural identity,
contexts, diagrams, regions, analyses, typed transforms, realization requests,
correspondences, derivations, traces, rejections, results, and package
contracts. Purpose-specific integrations also remain in their owning crates:

- `neume-core` owns core event and composition schemas;
- `neume-dsl` owns source-program denotation;
- `neume-dsl` owns canonical package-resolved program persistence;
- `neume-realize` owns canonical event-bearing plan persistence;
- `neume-history` owns Panproto VCS composition history;
- `neume-foreign` owns grammar-backed foreign views;
- `neume-effect` owns effect-theory protocol values; and
- `neume-olog` owns categorical presentation and query projections.

The two compilation-boundary carriers are now explicit.
`ElaboratedProgramCodec` persists the complete package-resolved typed program
without source text or an opaque AST. `MaterializationPlanCodec<E>` persists
the selected realization, exact event payloads, controls, fingerprints, and
output provenance. A decoded shared plan can serve playback, export,
highlighting, and history without rerunning realization.

## Runtime and audio boundary

```mermaid
flowchart LR
    Q["Materialized schedule"] --> S["neume-live session"]
    S --> E["neume-rt engine"]
    E --> I["Built-in synth or plugin"]
    I --> X["Per-bus audio"]
    X --> M["Mixer and sends"]
    M --> A["Audio device or WAV"]
```

`neume-live` maps scheduled voices and sections into tracks, clips, scenes,
routing, mixer state, and launch state. `neume-rt` owns transport,
sample-accurate event dispatch, audio and MIDI I/O, plugin hosting, and the
audio callback. `neume-synth` and `neume-dsp` provide the built-in sound
generators, effects, and meters.

Parsing, elaboration, Panproto projection, candidate generation, optimization,
and materialization run on the control side. Sparse schedule edits cross into
the engine as pre-materialized replacements. The callback advances transport,
dispatches due events, renders instruments and plugins, and mixes bounded
audio buffers.

The callback has explicit operational limits. Contention can produce a silent
block, and arbitrary third-party plugin code cannot be proven real-time safe
by Neume. Runtime telemetry is also an evolving surface. See
[Scheduling and real-time safety](./scheduling-and-rt-safety.md) for the
tested queue, capacity, and ownership contracts.

## Export, views, and history

MIDI, MPE, MusicXML, Reaper, and offline audio exports read the schedule.
Grammar-backed language views in `neume-foreign` preserve the structure
specified by each route and report losses on conversion.

The denoted Panproto schema feeds `neume-history` for revisions, diffs,
merges, and blame and `neume-olog` for categorical presentation and
queries. Both can use the canonical elaborated program and materialization
plan to retain compilation and event evidence.

## See also

- [Theory-indexed musical structure](./generalized-musical-structure.md)
- [Realization: feasibility, preference, and materialization](./realization-boundary.md)
- [Why Panproto?](./why-panproto.md)
- [Scheduling and real-time safety](./scheduling-and-rt-safety.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
- [Crate map](../reference/crate-map.md)
