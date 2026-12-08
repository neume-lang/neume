# neume-ext

`neume-ext` loads WebAssembly components that transform patterns or generate
new events. It runs the component with bounded fuel and validates its output.

> **Status:** Neume is prerelease. The component ABI may change without
> compatibility layers.

## Purpose

Add a guest and its manifest to the project, generate a lock, then activate
the locked component. The example declares a transform and a stateful
generator. Host tests exercise both exports from the WAT fixtures.
[Component fixtures](tests/fixtures/)

## Highlights

- Project activation against exact `neume-project` locks and manifests owned by
  `neume-ext-contract`.
- Safe locked-path resolution that rejects traversal and symbolic links.
- Atomic publication into the existing `PatternTransformRegistry` abstraction.
- An immutable, duplicate-rejecting registry for stateful Wasm generators.
- Deterministic versioned event and argument encoding.
- Fresh fuel-metered Wasmtime stores for every call.
- No host imports.
- Output validation before events return to Neume.

## Use

Declare each component and its separate manifest in a project specification:

```toml
schema_version = 2

[[components]]
id = "org.example.echo"
component = "extensions/echo.wasm"
manifest = "extensions/echo.toml"
license = "MIT"
permissions = []
```

The manifest names the capabilities implemented by those exact component
bytes:

```toml
schema_version = 1

[[transforms]]
name = "echo"

[generator]
name = "pulse"
```

Generate and save a project lock with `neume-project`, then activate only that
specification and exact lock at the application edge:

```rust
use neume_ext::{ExtensionHost, PatternTransformRegistry};

# fn example() -> Result<(), Box<dyn std::error::Error>> {
let host = ExtensionHost::new(1_000_000);
let activation = host.activate_locked_project(
    std::path::Path::new("piece.neume-spec.toml"),
    std::path::Path::new("piece.neume-lock.json"),
    PatternTransformRegistry::new(),
)?;

assert!(activation.transforms().get("echo").is_some());
assert!(activation.generators().get("pulse").is_some());
assert_eq!(activation.metadata()[0].identity, "org.example.echo");
# Ok(())
# }
```

The base transform registry is the application's complete native selection.
Activation rejects a component whose transform or generator name collides with
that base or with another activated component. No registry becomes observable
until every selected component has passed verification, compilation, import
checks, ABI checks, resource checks, and duplicate checks.

An application that uses `neume-app` can consume the activation with
`ProjectExtensionActivation::into_parts` and pass the returned transform
registry to `ApplicationCompositionRoot::assemble`. The other returned values
are the generator registry and activation evidence. The evidence records
the component kind, locked origin, ABI and manifest versions, license,
permissions, capabilities, and sandbox status.
The generic application root retains only the transform trait objects.

Verify the host and locked activation path with:

```sh
cargo test -p neume-ext
```

Start a portable guest from the maintained transform and generator scaffolds
in [`tests/fixtures`](./tests/fixtures). The host tests compile those exact WAT
sources through the public API, so they remain synchronized with the WIT world
and activation path.

## Failure model

Activation distinguishes project and lock failures from unsafe paths, byte
changes during preparation, invalid manifests, host compilation and import
failures, ABI mismatches, resource limits, and duplicate exported names.
Component calls continue to use the existing fuel, memory, table, instance,
payload, event, argument, and state ceilings in `HostLimits`.

Project `permissions` and `license` values are exact locked policy metadata.
They must match the verified specification, but they do not create host
authority. The Wasm linker remains empty, so filesystem, network, clocks,
ambient randomness, WASI, and other imports are denied.

## Boundaries

The host accepts a verified project selection and gives each activation
its transforms, generators, and metadata. The extension receives materialized
patterns through the Wasm ABI. Packages continue to own the types and rules
for structural realization, and native package dependencies are selected at
compile time. [Manifest contract](../neume-ext-contract/README.md)

## Documentation

See the [`neume-ext-contract` documentation](../neume-ext-contract/README.md),
the [package activation reference](../../book/src/reference/package-activation.md),
the [transform catalogue](../../book/src/reference/transforms.md), and the
[crate map](../../book/src/reference/crate-map.md).

[MIT license](../../LICENSE)
