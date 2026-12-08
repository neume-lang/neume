# Bundled package activation

The activation checks install a package in an application, compile a score
that uses it, schedule the realized notes, and inspect the result. Each
row records the checks for one fixture.

## Application owner

`neume_app::ApplicationCompositionRoot` is the single generic root type.
`neume-standard` installs the repository's bundled packages into that root,
freezes a deterministic `RegistrySnapshot`, and injects structural
realization boundaries into `neume-dsl`. The language crate does not install
musical packages by itself.

An embedding application may construct the same root type from different
public `PackageDefinition` values and realization boundaries. The matrix's
`external_echo` fixture exercises that route through `neume-app`.

Supply a complete `PatternTransformRegistry` when assembling the root.
Use `neume-standard` for the stock native transforms, or give the root a
registry assembled from native entries and verified WebAssembly extensions.

## Locked WebAssembly activation

`neume-ext` is the application-edge owner for Wasm activation. It consumes the
public project specification and exact lock owned by `neume-project`; it does
not define another project schema, package catalog, sandbox, or native ABI.

Activation follows one all-or-nothing sequence:

| Stage | Check |
| --- | --- |
| project verification | parse the specification and lock, then require the lock to match the canonical specification and every local byte |
| identity selection | accept all locked components or a named subset, and reject undeclared or repeated identities |
| safe resolution | permit only normal relative path components beneath the specification directory, with no symbolic link at any path segment |
| exact byte binding | read each manifest and component again, then compare its SHA-256 with the verified lock |
| metadata agreement | require declaration, lock, component ABI, manifest schema, capabilities, permissions, license, and identity to agree exactly |
| bounded host preparation | compile with Wasmtime, deny all imports, validate required exports, and apply the existing memory, table, instance, and payload ceilings |
| staged publication | reject duplicate names across native transforms, Wasm transforms, and Wasm generators before constructing frozen registries |

No partial registry is returned when any stage fails. The result provides the
complete transform registry through the existing `PatternTransformRegistry`
abstraction and a narrow immutable `WasmGeneratorRegistry`. Generator lookup
is by manifest name, and name iteration is lexically deterministic.

After inspecting any generators, an application can consume the frozen
activation with `ProjectExtensionActivation::into_parts`. It passes the
transform registry to `ApplicationCompositionRoot::assemble` or to
`neume_standard::assemble_with_transform_registry`. The returned activation
metadata stays available to inspection surfaces beside the transform and
generator registries. The generic root retains only pattern-transform trait
objects. It does not depend on `neume-ext`, Wasmtime, `neume-project`, live
state, audio runtime, CPAL, CLI, TUI, or UI code.

`ActivatedExtensionMetadata` is evidence for each component that completed
activation. It records the project-local identity, WebAssembly component kind,
component and manifest paths and digests, ABI and manifest versions, license,
permissions, versioned capabilities, and the `SandboxedPortable` trust
boundary. It is not another registry. Executable lookup remains in
`PatternTransformRegistry` and `WasmGeneratorRegistry`.

The locked `permissions` field records project policy. `neume-ext` uses
an empty linker, so its components receive no filesystem, network, clock,
randomness, WASI, or other host imports.

Failures remain assigned to their existing owners. Project drift, missing
files, and lock metadata mismatch are `neume-project` errors. Invalid component
manifests are `neume-ext-contract` errors. Compilation, ambient imports, fuel,
memory, resource ceilings, ABI exports, and ABI payloads are bounded host
errors. Activation itself reports unsafe paths, a change between verification
and preparation, undeclared selections, and duplicate exported names.

The executable acceptance coverage is
`crates/neume-ext/tests/project_activation.rs`. Its project is created outside
the workspace and proves deterministic transform dispatch through the public
DSL schedule path plus deterministic stateful generator progress. The same
suite covers malformed components, ambient imports, fuel and memory limits,
unsafe and symlinked paths, changed and missing bytes, manifest errors, exact
ABI, capability, permission, and license mismatches, and duplicate names.

## Choose an extension level

Choose an extension mechanism by the code you need to run and the authority
the application can grant it.

| Need | Choose | Capability ceiling | Origin and version evidence | Trust and authority |
| --- | --- | --- | --- | --- |
| Reuse ordinary musical source, declarations, macros, handlers, and local transforms | `.neu` source module | Everything expressible through the current language and imported declaration model | Locked module-root identity, file URI, and root content digest | Project source. It executes as Neume source under the compiler's normal rules. Review it as source. |
| Add new structural sorts, notation, analysis, constraints, policies, realizers, or application integration | native `neume-package` crate | Full public semantic package API and explicitly selected application dependencies | Exact package identity and semantic version, plus the selected application-build contract digest | Application native code. It has the process authority granted by the embedding application and must be reviewed like any Rust dependency. |
| Distribute a portable event transform or bounded stateful generator without native code | `neume-ext` WebAssembly component | Materialized pattern transforms and stateful generator slices declared by the current WIT world | Locked component identity, exact component and manifest digests, ABI identity, manifest schema, and capability versions | A lock proves bytes and policy only. `SandboxedPortable` applies only after `neume-ext` has denied imports, applied limits, validated exports, and staged atomic publication. |

Use a source module for reusable Neume declarations. For new structural
sorts or a semantic model, compile a native package into the application
that will use it. Use WebAssembly for portable transforms and generators
that fit the bounded ABI and can run without native process access.

## Maintained scaffolds

The repository keeps one executable scaffold per extension level:

| Level | Scaffold | Verification |
| --- | --- | --- |
| source module | `examples/modules` | the LSP scaffold test parses, resolves, and schedules each module through public compiler and application APIs |
| native package | `crates/neume-package/tests/fixtures/external-tradition` | the parent package test includes the package-only module, while the standalone workspace assembles the same definition through the public application root |
| WebAssembly guest | `crates/neume-ext/tests/fixtures` | host and project-activation tests compile the maintained transform and generator guests through public host APIs |

These are maintained examples, not parallel template implementations. Tests
consume their actual source files.

## Required surfaces

Every matrix fixture executes these surfaces in this order:

| Surface | Required observation |
| --- | --- |
| `parse` | package-importing `.neu` source produces a syntax tree |
| `elaborate` | package components resolve through the frozen registry |
| `denote` | the source projects to a non-empty Panproto schema |
| `transform` | at least one claimed structural action executes |
| `realize` | abstract structure reaches a selected concrete result |
| `schedule` | retained materialization enters the generic scheduler |
| `unparse` | the program produces canonical Neume source |
| `reparse` | canonical source parses and formats idempotently |
| `render` | concrete scheduled events reach an output adapter |
| `inspect` | stable structural and provenance evidence remains queryable |

The machine-readable surface order is
`crates/neume-cli/tests/fixtures/cross_theory_acceptance.json`. The executable
owner is `crates/neume-cli/tests/cross_theory_acceptance.rs`.

## Fixture inventory

| Fixture ID | Bundled package or extension | Tutorial |
| --- | --- | --- |
| `tonal_keyboard` | `org.neume.tonal.western` | [Afterglow](../tutorials/17-tonal-jazz-keyboard/index.md) |
| `satb_counterpoint` | `org.neume.traditions.counterpoint` | [Evening Canticle](../tutorials/18-satb-counterpoint/index.md) |
| `pitch_class_serial` | `org.neume.theory.pitch_class_set_serial` | [Ordered Crossing Lines](../tutorials/13-serial/index.md) |
| `ratio_spectral` | `org.neume.ratio_spectral` | [Inharmonic Breath](../tutorials/14-spectral/index.md) |
| `directional_modal` | `org.neume.theory.directional_modal` | [Directional Yaman](../tutorials/15-directional-yaman/index.md) |
| `cyclic_interlocking` | `org.neume.structure.cyclic_interlocking` | [Bronze Flower](../tutorials/16-cyclic-interlocking/index.md) |
| `external_echo` | test-owned external package | no tradition tutorial |

Each fixture supports all ten surfaces. The current matrix therefore records
70 supported cells and 0 unsupported cells out of 70.

## Related activated surfaces

Each matrix row follows a distinct package architecture from source
through inspection.

| Surface | Public owner | Executable tutorial |
| --- | --- | --- |
| bounded Maqam Rast frame and ornaments | `neume-genres`, `neume-core`, `neume-dsl` | [Maqam Rast](../tutorials/11-maqam-rast/index.md) |
| scoped Javanese pathet context | `neume-modal`, `neume-cyclic` | [Javanese gongan](../tutorials/07-javanese-gamelan/index.md) |
| coordinated cyclic transition | `neume-cyclic`, `neume-genres`, `neume-dsl` | [Javanese structural transition](../tutorials/07-javanese-gamelan/03-tempo-density-and-irama.md) |
| continuous pitch gesture | `neume-core`, `neume-output`, `neume-synth` | [Continuous glide](../tutorials/19-continuous-pitch/index.md) |

`neume-book-tests` checks these tutorial features through targeted
examples and ordinary parsing and scheduling.

## Status semantics

`supported` means that the checked-in fixture executed the claimed public path
and its evidence matched the matrix. It does not mean:

- every value admitted by the package has been exhaustively tested;
- every target device can realize every structural value;
- passing software invariants prove musical quality or cultural authenticity;
- the package API is stable during the prerelease.

The workspace is fully prerelease. Public shapes may change through clean
breaking revisions when a more general abstraction is needed.

## Commands

```text
cargo test -p neume-cli --test cross_theory_acceptance
cargo test -p neume-book-tests
```

For the task-oriented workflow, see
[Verify a structural package from source to inspection](../how-to/verify-package-activation.md).
