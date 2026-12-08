# Crate map

`neume-core` defines events and time for any score. Model crates such as
`neume-tonal` add vocabulary and operations for a musical tradition.
Crate ownership may change between prereleases.

For per-crate Rust API documentation, run `cargo doc --workspace --open` in the workspace root, or browse the source under [`crates/`](https://github.com/neume-lang/neume/tree/main/crates) on GitHub.

## Algebraic core

The data types that compose into music: events, patterns, voices, sections, compositions, plus the categorical algebras and registries that compose them.

| Crate | One-line role |
| --- | --- |
| [`neume-core`](https://github.com/neume-lang/neume/tree/main/crates/neume-core) | Immutable `Event`, `Pattern<E>`, `Voice<E>`, `Section<E>`, `Composition<E>`, `Album<E>`, ticks / meter, plus the panproto Schema definitions for each and the migrations between them. |
| [`neume-structure`](https://github.com/neume-lang/neume/tree/main/crates/neume-structure) | Theory-indexed structural IDs, finite axes and index maps, musical contexts, diagrams, regions, analyses, and derivation carriers. |
| [`neume-cat`](https://github.com/neume-lang/neume/tree/main/crates/neume-cat) | Categorical traits and bounded law checkers for categories, weighted paths, correspondences, projection functors, and realization lifts. The core traits use Rust types. Theory presentations and model evidence use `panproto-gat`. |
| [`neume-analysis`](https://github.com/neume-lang/neume/tree/main/crates/neume-analysis) | Registered feature analyzers over patterns and structural analysis carriers from `neume-structure`. |
| [`neume-constraint`](https://github.com/neume-lang/neume/tree/main/crates/neume-constraint) | Reusable hard and soft multi-voice constraints consumed by realization policies. |
| [`neume-solve`](https://github.com/neume-lang/neume/tree/main/crates/neume-solve) | Finite-domain solving from declared domains, including reusable CSP search machinery for realization. |
| [`neume-stoch`](https://github.com/neume-lang/neume/tree/main/crates/neume-stoch) | Reproducible stochastic carriers, kernels, and walks. |
| [`neume-bus`](https://github.com/neume-lang/neume/tree/main/crates/neume-bus) | Wiring-diagram-typed substitution trees and `PortKind` validation. `TypedBusOperad` implements the checked `ColoredOperad` interface with identities and profiles for every port kind. |
| [`neume-effect`](https://github.com/neume-lang/neume/tree/main/crates/neume-effect) | The unified Effect Theory with nine families, a free-monad-shaped `Term<R>`, and handler composition. |
| [`neume-features`](https://github.com/neume-lang/neume/tree/main/crates/neume-features) | Per-axis `Features` structs (pitch / rhythm / groove / motif / form / control / space / timbre / interaction) carrying the parameters that recipes and genres bind to. |
| [`neume-recipe`](https://github.com/neume-lang/neume/tree/main/crates/neume-recipe) | Recipe resolution and bridges with checked section and merge-homomorphism equations; morphism-level lifts live in `neume-cat`. |
| [`neume-genres`](https://github.com/neume-lang/neume/tree/main/crates/neume-genres) | The genre registry: `Genre` data type, conflict policies, bounded-law-checked default-mediated merge, and per-axis recipe lookup tables (`PITCH_RECIPES`, `RHYTHM_RECIPES`, ...). |
| [`neume-transform`](https://github.com/neume-lang/neume/tree/main/crates/neume-transform) | Qualified sorts, free typed transform terms, execution classes, lawful structural focus, handlers, and immutable derivation traces. |
| [`neume-realize`](https://github.com/neume-lang/neume/tree/main/crates/neume-realize) | Hard constraints, soft costs, requests, bounded candidate generation, global path optimization, live horizons, correspondences, derivations, assignments, and materialization plans. |
| [`neume-hierarchy`](https://github.com/neume-lang/neume/tree/main/crates/neume-hierarchy) | The free hierarchy `FreeHierarchy<E>`, plus analytical reductions (GTTM time-span, GTTM prolongational, Schenkerian prolongation, Narmour implication-realisation, nested-cyclic). |
| [`neume-ornament`](https://github.com/neume-lang/neume/tree/main/crates/neume-ornament) | Tuning-aware ornament gestures and reusable realization helpers. |
| [`neume-olog`](https://github.com/neume-lang/neume/tree/main/crates/neume-olog) | Spivak ologs as Panproto schemas: generalized architecture projection and named paths, union, slice, rename, intersect, reverse, transitive closure, and DOT rendering. |
| [`neume-panproto`](https://github.com/neume-lang/neume/tree/main/crates/neume-panproto) | Central structural-schema and strict identity-preserving wire boundary into Panproto; current codecs cover identities, contexts, diagrams, regions, analyses, typed transforms, and realization evidence. |

## Structural packages

Packages add tradition-specific sorts, vocabulary, transformations,
constraints, policies, realizers, diagnostics, and notation through the open
registry. A score selects the packages that fit the music it represents.

| Crate | One-line role |
| --- | --- |
| [`neume-package`](https://github.com/neume-lang/neume/tree/main/crates/neume-package) | Certified package contracts, public component implementations, model evidence, diagnostics, and deterministic immutable registry snapshots. |
| [`neume-tonal`](https://github.com/neume-lang/neume/tree/main/crates/neume-tonal) | Spelling-aware Western tonal sonorities, contextual analyses, typed progressions and transforms, editable notation views, and keyboard realization policies. |
| [`neume-serial`](https://github.com/neume-lang/neume/tree/main/crates/neume-serial) | Pitch-class sets, ordered series, set-class and serial transforms, and their package registration. |
| [`neume-spectral`](https://github.com/neume-lang/neume/tree/main/crates/neume-spectral) | Exact ratios, ratio lattices, partial spectra, explicit tuning targets, and capability-aware realizations. |
| [`neume-modal`](https://github.com/neume-lang/neume/tree/main/crates/neume-modal) | Theory-neutral directional melodic contours plus opt-in modal-framework packages and realization rules. |
| [`neume-cyclic`](https://github.com/neume-lang/neume/tree/main/crates/neume-cyclic) | Theory-neutral cyclic hierarchies and complementary/interlocking ensemble assignments. |

## Surface language

The parser, abstract syntax tree, and compiler for `.neu` source.

| Crate | One-line role |
| --- | --- |
| [`neume-grammar`](https://github.com/neume-lang/neume/tree/main/crates/neume-grammar) | The tree-sitter grammar for `.neu` files. Ships the `LANGUAGE` constant, the precompiled `parser.c`, and `highlights.scm`. Its C FFI shim is the parser boundary. |
| [`neume-dsl`](https://github.com/neume-lang/neume/tree/main/crates/neume-dsl) | The DSL frontend: AST, tree-sitter walker, canonical unparser, module and macro expansion, structural type checking, package resolution, effect handlers and runtime provider contracts, structural realization boundary, and generic pattern scheduling. |

## Pattern transforms and history

The one-way pattern-transform registry and the panproto-vcs facade.

| Crate | One-line role |
| --- | --- |
| [`neume-pattern-transform`](https://github.com/neume-lang/neume/tree/main/crates/neume-pattern-transform) | Every built-in one-way pattern transform (`humanize`, `swing`, `strip`, `fade_in`, `fade_out`, `velocity_arc`, `vinyl_drift`, `ghost`, `grace`, `accent`, `approach`, `phrase`, `noise`, `push_pull`, `color`, `density`, `glide`, ...) plus the runtime `PatternTransformRegistry` keyed on typed `PatternTransformArg` dispatch. |
| [`neume-ext-contract`](https://github.com/neume-lang/neume/tree/main/crates/neume-ext-contract) | Metadata-only component manifest schema, exact WIT ABI identity, and canonical versioned capability projection. |
| [`neume-ext`](https://github.com/neume-lang/neume/tree/main/crates/neume-ext) | Fuel-metered WebAssembly component extensions for pattern transforms. |
| [`neume-history`](https://github.com/neume-lang/neume/tree/main/crates/neume-history) | Facade over `panproto-vcs` for composition history: commit, branch, three-way schema merge, blame, bisect, merge-base, is-ancestor, schema-at, olog-of-revision. |

## Real-time runtime

The audio thread plus everything it needs to make sound.

| Crate | One-line role |
| --- | --- |
| [`neume-engine`](https://github.com/neume-lang/neume/tree/main/crates/neume-engine) | Transport, tempo maps, bounded event scheduling, click and built-in synthesis, clip playback, and insert and send effects. Builds for native targets and `wasm32-unknown-unknown`. |
| [`neume-sdk`](https://github.com/neume-lang/neume/tree/main/crates/neume-sdk) | Bounded native C rendering over prepared frame batches, with C wire conformance and owner-backed preview fixtures. |
| [`neume-rt`](https://github.com/neume-lang/neume/tree/main/crates/neume-rt) | Native real-time I/O and hosting: audio through CPAL, MIDI through midir, OSC, Link sync, and CLAP and VST3 plugin discovery, hosting, and windows. |
| [`neume-synth`](https://github.com/neume-lang/neume/tree/main/crates/neume-synth) | The built-in polyphonic multi-timbral synth: subtractive voices, 6-operator FM, sample player, wavetable, GM drum kit + Kick909 / Snare909 / 808 drum patches, plus the preset library. |
| [`neume-dsp`](https://github.com/neume-lang/neume/tree/main/crates/neume-dsp) | Real-time-safe stereo audio effects: EQ8, compressor, FDN reverb, delay, saturator, limiter, bit-crush, coarse pitch, formant filter, LUFS meter, spectrum, automation, chain. |
| [`neume-live`](https://github.com/neume-lang/neume/tree/main/crates/neume-live) | Session-view live runtime: tracks × scenes matrix, mixer, launch quantization, undo, project save / load, plugin host wiring, runtime command channel, MIDI clock master / slave. |
| [`neume-devices`](https://github.com/neume-lang/neume/tree/main/crates/neume-devices) | External device profiles: USB identity, port roles, channel layouts, CC tables, capability projection, and default-mediated profile merge. |

## Application assembly

The generic root and repository package selection are separate from command,
editor, and runtime hosts.

| Crate | One-line role |
| --- | --- |
| [`neume-app`](https://github.com/neume-lang/neume/tree/main/crates/neume-app) | The generic `ApplicationCompositionRoot`, package assembly and scheduling, revisioned documents, and contextual package completions. |
| [`neume-standard`](https://github.com/neume-lang/neume/tree/main/crates/neume-standard) | The concrete six-package repository selection and its realization adapters, assembled through `neume-app` without defining another root type. |
| [`neume-project`](https://github.com/neume-lang/neume/tree/main/crates/neume-project) | Metadata-only project specification, deterministic local lock, content digests, resolution diagnostics, and per-field provenance. |
| [`neume-bundle`](https://github.com/neume-lang/neume/tree/main/crates/neume-bundle) | Checked deterministic transport envelope over exact project specifications, locks, live snapshots, source, distributable content, and explicit external host requirements. |
| [`neume-atproto`](https://github.com/neume-lang/neume/tree/main/crates/neume-atproto) | AT Protocol score reference and revision previews, with pinned Panproto Lexicons and exact source verification. |
| [`neume-control`](https://github.com/neume-lang/neume/tree/main/crates/neume-control) | The single revisioned live application command, query, and bounded subscription port, plus its locally authenticated JSON-RPC edge. |
| [`neume-ableton-set`](https://github.com/neume-lang/neume/tree/main/crates/neume-ableton-set) | Bounded, SDK-decoupled Ableton Live Set selection and optimistic patch values with explicit capabilities, requirements, losses, and revision checks. It is not a universal DAW model or a `neume-live` project variant. |
| [`neume-jsonrpc`](https://github.com/neume-lang/neume/tree/main/crates/neume-jsonrpc) | Finite Content-Length JSON framing shared by the LSP and live application protocol adapters. |

## Foreign and output

Cross-language bridges and file-format writers.

| Crate | One-line role |
| --- | --- |
| [`neume-foreign`](https://github.com/neume-lang/neume/tree/main/crates/neume-foreign) | Language codecs plus capability-indexed score, pattern, transform, tuning, harmony, routing, and automation routes over their existing semantic owners. Complements, normalization, loss, ambiguity, binary carriers, and downstream evidence remain explicit. |
| [`neume-output`](https://github.com/neume-lang/neume/tree/main/crates/neume-output) | File-format writers: Standard MIDI File (Type 0 and Type 1), MusicXML 4.0 partwise, Reaper RPP project, plus control-pattern emission for downstream tooling. Lilypond emission lives in `neume-foreign` because it goes through the panproto-parse pretty driver, not a string writer. |
| [`neume-corpus`](https://github.com/neume-lang/neume/tree/main/crates/neume-corpus) | Validated repertoire ingestion and pooled feature distributions. |
| [`neume-steer`](https://github.com/neume-lang/neume/tree/main/crates/neume-steer) | Deterministic objective-guided exploration of transform chains. |

## Command surface

The application and editor-facing binaries.

| Crate | One-line role |
| --- | --- |
| [`neume-cli`](https://github.com/neume-lang/neume/tree/main/crates/neume-cli) | The `neume` command-line binary: source checking and formatting, expansion and linting, playback and export, package discovery, structural inspection, grouped project/plugin/history operations, olog queries, MIDI helpers, completion scripts, and manual generation. |
| [`neume-lsp`](https://github.com/neume-lang/neume/tree/main/crates/neume-lsp) | The `neume-lsp` editor service: compiler diagnostics, stable-identity hover, package and local completion, navigation, rename, canonical formatting, semantic tokens, and package contract help over standard Language Server Protocol framing. |
| [`neume-tui`](https://github.com/neume-lang/neume/tree/main/crates/neume-tui) | The `neume-tui` terminal user interface binary: composition mode + improv mode, source pane with playback highlighting, ex-style command registry, language-view picker, instrument / effect / preset pickers, scope / spectrum / LUFS / MIDI-monitor inspectors. |
| [`neume-web`](https://github.com/neume-lang/neume/tree/main/crates/neume-web) | The WebAssembly worker bridge for the browser workbench's revisioned source, completions, and built-in synth preview. |
| [`neume-py`](https://github.com/neume-lang/neume/tree/main/crates/neume-py) | Python bindings for composition, parsing, and analysis workflows. |

## Documentation support

| Crate | One-line role |
| --- | --- |
| [`neume-book-tests`](https://github.com/neume-lang/neume/tree/main/crates/neume-book-tests) | Runs book examples, Rust API snippets, and documentation checks. |

## Dependency direction

The principal semantic boundaries follow this direction:

| Crate or family | Owns |
| --- | --- |
| `neume-core` | Representation-independent events, time, patterns, execution primitives, and stable semantic IDs. |
| `neume-structure` | Theory-indexed diagrams, contexts, regions, analyses, correspondences, and structural provenance. |
| `neume-cat` | Categorical traits, theory presentations, and finite law utilities. |
| `neume-transform` | Typed transform terms, evaluation classes, lawful focus, handlers, and traces. |
| `neume-analysis` | Algorithms that produce structural analysis carriers. |
| `neume-realize` | Constraints, candidate generation, weighted search, correspondences, realization, and materialization. |
| `neume-package` | The external package contract and explicit registry. |
| `neume-tonal`, `neume-serial`, `neume-spectral`, `neume-modal`, `neume-cyclic` | Bundled opt-in musical models and composer-facing ergonomics. |
| `neume-dsl` | Parsing, resolution, type checking, expansion, formatting, and semantic compilation against an injected registry. |
| `neume-app` | The application root, revisioned editing, action catalog, and package completion responses for editors. |
| `neume-standard` | The repository's concrete package selection and realization adapters. |
| `neume-ext-contract` | Metadata-only component manifest and exact ABI identity shared by hosts and project tooling. |
| `neume-project` | Declarative project references, deterministic locks, local content evidence, and field provenance. |
| `neume-bundle` | Safe archive paths, streaming checksums, transport limits, external requirement reports, and staged publication over documents owned by `neume-project` and `neume-live`. |
| `neume-ableton-set` | The bounded Live-specific selection DTO, capability accounting, source revision digest, and atomic optimistic patch. SDK and transport types terminate in a future edge adapter. |
| `neume-panproto` | The generalized structural bridge into Panproto for identities, contexts, diagrams, regions, analyses, typed transforms, realization evidence, and package contracts. Purpose-specific core schemas, denotation, history, foreign-language, effect, and olog integrations remain in their owning crates. |
| Package-owned view modules plus `neume-foreign` | Bidirectional structural and notation views with explicit complements. |
| `neume-output` | One-way concrete file exports. |

Package and application crates depend on shared score types. Packages
register typed operations against those types.

## See also

- [Reference: CLI](./cli.md) for the CLI's full surface.
- [Reference: language server](./language-server.md) for editor protocol features.
- [Reference: TUI](./tui.md) for the TUI's full surface.
- [Explanation: architecture](../explanation/architecture.md) for the dataflow across crates.
