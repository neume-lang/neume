# Project specification and lock

A project specification declares the local source and integration environment
needed to resolve a Neume project. A project lock records the exact normalized
declarations and local bytes observed during resolution.

The suffix identifies which file to pass to each command.

| Artifact | Conventional suffix | Encoding | Owner |
| --- | --- | --- | --- |
| Project specification | `.neume-spec.toml` | TOML | `neume-project` |
| Project lock | `.neume-lock.json` | JSON | `neume-project` |
| Runtime performance snapshot | `.neume-project` | JSON | `neume-live` |
| Component manifest | component-selected `.toml` path | TOML | `neume-ext-contract` |

Use the specification and lock for source dependencies such as module
roots, components, profiles, and adapters. Use a `.neume-project` snapshot
for faders, transport settings, plugin parameters, tracks, and takes.

## Specification schema

The current `schema_version` is `2`. Unknown fields, unsupported versions,
duplicate identities, empty required strings, absolute paths, and paths with a
root prefix are rejected.

```toml
schema_version = 2

[[module_roots]]
id = "composition-library"
path = "modules"
license = "MIT"
permissions = ["read_source"]

[[components]]
id = "transpose"
component = "extensions/transpose.wasm"
manifest = "extensions/transpose.toml"
license = "MIT"
permissions = ["project_events"]

[[device_profile_roots]]
id = "controllers"
path = "profiles/devices"
license = "MIT"

[[audio_profile_roots]]
id = "studio"
path = "profiles/audio"
license = "MIT"

[audio_profile]
root = "studio"
profile = "tracking-room.toml"

[[assets]]
id = "hall-impulse"
path = "assets/hall.wav"
license = "CC0-1.0"

[[adapters]]
id = "supercollider"
path = "adapters/supercollider.toml"
license = "MIT"
permissions = ["network_loopback"]

[[native_packages]]
id = "org.neume.tonal.western"
version = "0.1.0"
application_build_sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
license = "MIT"
capabilities = ["analyze", "realize"]
permissions = []
```

All paths are resolved relative to the specification file. Resolution is
local-only and performs no registry lookup, package download, or network
request.

### Top-level fields

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | integer | Must be `2`. |
| `module_roots` | content references | Files or directories made available after an importing file's own directory by the project-aware `.neu` import resolver. |
| `components` | component references | WebAssembly component bytes paired with separately owned manifests. |
| `device_profile_roots` | content references | Roots interpreted by the external-device profile owner. |
| `audio_profile_roots` | content references | Roots interpreted by the audio profile owner. |
| `audio_profile` | optional audio-profile binding | Selects one safe relative profile file from a declared audio-profile root. |
| `assets` | content references | Files or trees interpreted by their eventual consumer. |
| `adapters` | content references | Configuration for external engines or protocol adapters. |
| `native_packages` | native package requirements | Exact packages required from a selected application build. |

Every collection is optional and defaults to an empty list. Resolution sorts
each collection by `id`. Permission and capability lists are also sorted and
deduplicated. Authoring order therefore does not affect canonical
specification or lock bytes.

A directory module root contributes every indexed `.neu` descendant. A file
module root contributes exactly that locked `.neu` file and uses its parent
directory for the existing import resolver's search step. Consumers must still
filter results to declared locked content, so an undeclared sibling file does
not enter the project index merely because it shares that parent.

### Content references

`module_roots`, both profile-root collections, `assets`, and `adapters` share
this shape:

| Field | Required | Meaning |
| --- | --- | --- |
| `id` | yes | Stable project-local identity, at most 128 ASCII letters, digits, `.`, `/`, `_`, or `-`. |
| `path` | yes | Specification-relative ordinary file or directory. Symlinks are rejected during locking. |
| `license` | yes | SPDX expression or a project-specific license identifier. |
| `permissions` | no | Consumer permissions, sorted and deduplicated during normalization. |

Keep USB identity, port roles, channel layouts, and audio settings in
the profile files. The specification names their roots.

### Audio profile binding

`audio_profile` selects a file without interpreting its contents:

| Field | Required | Meaning |
| --- | --- | --- |
| `root` | yes | An `id` declared in `audio_profile_roots`. Unknown roots fail normalization. |
| `profile` | yes | A nonempty path relative to the selected root. Absolute paths, `.` components, and `..` traversal are rejected. |

The lock records `root` and `profile` with project-specification provenance. It
also records `profile_sha256` with local-content provenance naming the complete
specification-relative path. Locking requires the selection to be an ordinary
file. `neume-project` does not parse that file. `neume-rt` owns the strict
audio-profile schema, source and invocation precedence, device negotiation,
fallback policy, and physical open plan.

A project without audio can omit `audio_profile`. If set, it must
identify the exact ordinary file. A missing file, directory, symlink,
traversal attempt, or digest change is an error.

### Component references

A component entry has `id`, `component`, `manifest`, `license`, and optional
`permissions`. The two paths are independent specification-relative files.
Locking parses the manifest with `neume-ext-contract` and records:

- the digest of the component bytes;
- the digest and schema version of the manifest;
- the exact `neume:ext/transform@1.0.0` WIT package and world identity; and
- sorted, versioned transform and generator capabilities derived from the
  manifest.

The project specification grants policy to a component, but does not redefine
its exports or activate it. Wasmtime activation remains the responsibility of
`neume-ext`.

### Native package requirements

A native package entry has `id`, exact `version`, expected
`application_build_sha256`, `license`, and optional `capabilities` and
`permissions`. The digest must contain exactly 64 lowercase hexadecimal
characters.

The lock records this compile-time requirement with the source classification
`application_build_requirement`. The provenance points to
`native_packages[id]`, whose declaration kind supplies the classification.
To check whether the application satisfies the requirement, compare it with
the packages and contract digests exposed by the selected composition root.
That check reports a missing package or a changed contract.

## Canonical lock

The lock is strict JSON with `schema_version = 2`. `ProjectLock` contains:

| Field | Meaning |
| --- | --- |
| `specification_sha256` | SHA-256 of the normalized canonical TOML specification. |
| `module_roots` | Locked module-root identities, paths, kinds, digests, licenses, and permissions. |
| `components` | Locked component and manifest digests, ABI, capabilities, license, and permissions. |
| `device_profile_roots` | Locked device-profile root content. |
| `audio_profile_roots` | Locked audio-profile root content. |
| `audio_profile` | Locked root identity, safe relative profile path, and exact selected-file digest. |
| `assets` | Locked asset content. |
| `adapters` | Locked adapter configuration content. |
| `native_packages` | Locked declarations of required build packages. |

Every resolved field is encoded as a value plus provenance:

```json
{
  "value": "modules",
  "provenance": {
    "source": {
      "kind": "project_specification"
    },
    "field": "module_roots[composition-library].path"
  }
}
```

The provenance source is one of:

| Source | Meaning |
| --- | --- |
| `project_specification` | The normalized authored declaration supplied the value. |
| `local_content` | Exact bytes at a specification-relative path supplied the kind or digest. |
| `component_manifest` | A separately owned, digest-qualified component manifest supplied metadata. |
| `component_contract` | The lightweight ABI contract fixed the ABI identity. |

The lock uses `project_specification` provenance for native package
requirements. Verification against a composition root is a separate check.

### Content digests

Ordinary files are hashed from their exact bytes. Directories are traversed
recursively, with relative paths sorted before hashing. The directory digest
frames entry kind, UTF-8 relative path length, path bytes, content length, and
content bytes using fixed-width lengths. Creation order and filesystem
enumeration order cannot affect the result. Symlinks and unsupported file
kinds fail instead of being followed or ignored.

Canonical lock output is pretty JSON with stable struct-field and entry order
and one trailing newline. `save_lock` writes a temporary file in the lock's
own directory, flushes it, and atomically replaces the destination.

## Verification and diagnostics

`verify_lock` recomputes the normalized specification and all referenced local
content. It distinguishes these failures:

| Failure | Meaning |
| --- | --- |
| specification schema mismatch | The specification version is unsupported. |
| lock schema mismatch | The lock version is unsupported. |
| invalid field | An identity, path, digest, or required string is malformed. |
| duplicate identity | Two entries in one category use the same `id`. |
| missing content | A declared file or directory does not exist. |
| unsupported content | A reference is a symlink or another unsupported object. |
| specification changed | Canonical specification digest differs. |
| content changed | File or directory content digest differs. |
| content kind changed | A locked file became a directory, or the reverse. |
| lock metadata changed | Resolved fields differ despite matching specification and bytes. |

Errors include the exact stable field path and relevant filesystem path. No
fallback selects a different component, profile, asset, or package.

## Command line interface

Generate or replace the default sibling lock:

```console
neume project lock piece.neume-spec.toml
```

The default output is `piece.neume-lock.json`. Select another output with
`--output`.

Inspect normalized metadata without reading any referenced file:

```console
neume project metadata piece.neume-spec.toml
```

Verify and include an existing lock in the result:

```console
neume project metadata piece.neume-spec.toml \
  --lock piece.neume-lock.json
```

Metadata is printed as JSON. Without `--lock`, `lock_status` is
`not_supplied`, and missing component, asset, or profile files do not prevent
inspection. With `--lock`, every referenced byte is verified and
`lock_status` is `verified` only on exact agreement.

## Language server request

The language server advertises `neumeProjectMetadata: true` under its
experimental capabilities and accepts the metadata-only custom request:

```json
{
  "jsonrpc": "2.0",
  "id": 8,
  "method": "neume/projectMetadata",
  "params": {
    "specification": "/absolute/path/piece.neume-spec.toml",
    "lock": "/absolute/path/piece.neume-lock.json"
  }
}
```

`lock` is optional. The request calls the same `neume-project` inspection API
as the CLI. It does not instantiate Wasmtime, start audio, discover hardware,
or turn profile roots into editor-owned schemas. With a verified lock,
`neume-lsp` may build its own discardable index of `.neu` files declared by
locked module roots. That index remains a read-only editor projection and
does not change project metadata or module resolution ownership.

## Rust API

The primary functions are:

| Function | Contract |
| --- | --- |
| `load_specification` | Parse, validate, sort, and deduplicate specification metadata. |
| `generate_lock` | Resolve every local byte and produce a deterministic lock. |
| `save_lock` | Atomically write canonical lock JSON. |
| `load_lock` | Parse and structurally validate lock JSON. |
| `verify_lock` | Compare a lock with the current specification and local bytes. |
| `inspect_project` | Return normalized metadata, optionally with a verified lock. |

## See also

- [Project file (`.neume-project`)](./project-format.md) for mutable runtime
  performance state.
- [Checked project bundles](./project-bundles.md) for transporting the exact
  specification, lock, snapshot, source, and locked bytes together.
- [Device profiles](./device-profiles.md) for external-device profile content.
- [Language server](./language-server.md) for the complete editor protocol.
- [Crate map](./crate-map.md) for dependency and ownership boundaries.
