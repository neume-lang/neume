# neume-ext-contract

`neume-ext-contract` reads the TOML manifest for a Neume Wasm component.
The manifest names the transforms and generator the component can export.

> **Status:** Neume is prerelease. Component metadata and ABI contracts may
> change cleanly without compatibility layers.

## Purpose

Read each manifest to inspect its declared capabilities before opening
a locked project. The builder and host share the manifest types and the
`neume:ext/transform@1.0.0` ABI identity.

## Highlights

- Strict versioned component-manifest schema.
- Exact `neume:ext/transform@1.0.0` ABI identity.
- Canonical versioned transform and generator capability projection.
- No Wasmtime, audio, runtime, UI, or protocol dependency.

## Use

`Manifest::from_toml` checks the document as it reads it. Here we declare
a transform named `transpose` and read the corresponding capability.

```rust
use neume_ext_contract::Manifest;

let manifest = Manifest::from_toml(
    "schema_version = 1\n[[transforms]]\nname = \"transpose\"\n",
)?;
assert_eq!(manifest.capabilities()[0].name, "transpose");
# Ok::<(), neume_ext_contract::ManifestError>(())
```

[Manifest implementation and tests](src/lib.rs)

## Boundaries

The manifest records what one component declares. `neume-project` checks
that the expected bytes are in the lock, and `neume-ext` validates and
activates the component itself.

## Documentation

See the [project specification
reference](../../book/src/reference/project-specification.md) and the
[`neume-ext` documentation](../neume-ext/README.md).

[MIT license](../../LICENSE)
