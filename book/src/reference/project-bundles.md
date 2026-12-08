# Checked project bundles

A `.neume-bundle` packages a verified project for a compatible host while
preserving the exact bytes of its project files.

| Concern | Authority |
| --- | --- |
| Declarative local environment | `neume-project::ProjectSpecification` |
| Exact resolution and local content digests | `neume-project::ProjectLock` |
| Mutable performance state | `neume_live::Project` |
| Checked transport of those documents and bytes | `neume-bundle::BundleManifest` |

The bundle manifest contains archive paths, entry roles, byte lengths,
checksums, external requirements, and a render-input witness. It contains no
mixer model, module-resolution model, package contract, audio profile schema,
or component manifest schema.

## Pack a project

Packing starts from an existing specification, verified lock, and live project
snapshot:

```console
neume project bundle pack piece.neume-spec.toml \
  --lock piece.neume-lock.json \
  --project piece.neume-project \
  --output piece.neume-bundle
```

Use relative paths for the source and recorded takes. Packing copies the
snapshot bytes exactly, so these paths must resolve after the bundle moves.

Packing performs these checks:

1. Load and verify the existing project lock against the specification and
   every locked local object.
2. Parse the existing `.neume-project` snapshot with its strict owner schema.
3. Hash its exact source and compare that digest with `source_sha256`.
4. Walk every locked distributable file and directory without following
   symbolic links.
5. Include recorded takes and any explicitly selected stems.
6. Verify the owner lock again after the walk.
7. Reopen, rehash, and stream every ordinary file into a temporary archive.
8. Publish the completed archive only if every final digest still agrees.

Files are copied through a fixed-size buffer. Audio assets, takes, and stems
are not accumulated in memory.

### Optional stems

Add a rendered stem and its owner manifest with specification-relative paths:

```console
neume project bundle pack piece.neume-spec.toml \
  --lock piece.neume-lock.json \
  --project piece.neume-project \
  --stem stems/drums.wav \
  --stem-manifest stems/manifest.json \
  --output piece.neume-bundle
```

The bundle labels these files with the `stem` and `stem_manifest` archive
roles and copies them unchanged.

## Distributable and external content

The archive includes exact bytes for:

- the specification, lock, `.neume-project` snapshot, and `.neu` source;
- locked module roots;
- locked WebAssembly components and their manifests;
- locked device-profile and audio-profile roots;
- locked assets and adapter files;
- recorded take files referenced by the live snapshot; and
- optional stems and stem manifests.

The archive never copies proprietary plugin binaries, physical devices, or
native packages compiled into an application. Native package requirements are
derived only from the verified project lock. Plugin and device requirements
must be declared explicitly:

```console
neume project bundle pack piece.neume-spec.toml \
  --lock piece.neume-lock.json \
  --project piece.neume-project \
  --require-plugin com.example.synth@4.0 \
  --require-device studio-interface@2 \
  --output piece.neume-bundle
```

Requirement spellings are `ID`, `ID@VERSION`, or `ID@VERSION#SHA256`.
Version and digest are optional for plugins and devices because some owners do
not expose stable values. A native package requirement always carries the
exact lock version and application-build contract digest.

## Inspect compatibility

Inspection validates the complete canonical archive and reports requirements
that the receiving host did not advertise:

```console
neume project bundle inspect piece.neume-bundle \
  --available-plugin com.example.synth@4.0 \
  --available-device studio-interface@2 \
  --available-native-package org.neume.tonal.western@0.1.0#0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
```

An identity-only requirement accepts a matching host capability that also
provides a version or digest. A requirement that names a version or digest
requires exact equality.

The JSON result contains the complete manifest and `missing_requirements`.
Inspection starts no audio, instantiates no component, and loads no plugin.

## Unpack on a compatible host

Unpacking uses the same host-capability flags:

```console
neume project bundle unpack piece.neume-bundle \
  --destination ./piece-copy \
  --available-plugin com.example.synth@4.0 \
  --available-device studio-interface@2
```

If a requirement is missing, unpacking reports the complete missing set before
creating a staging directory. Otherwise it:

1. validates manifest framing, canonical JSON, paths, entry metadata, limits,
   and all payload digests;
2. parses the exact owner documents with their existing schemas;
3. streams every file into a fresh staging directory and rechecks each digest;
4. runs `neume_project::verify_lock` against the staged tree; and
5. publishes the staging directory with one filesystem rename.

A destination found during preflight is rejected. The rename is one atomic
filesystem operation for readers, but it is not a cross-process lock. Programs
that permit concurrent writers in the destination parent must coordinate them.

The unpacked specification, lock, live snapshot, and source are byte-for-byte
equivalent to the originals. Their relative layout is preserved, so the
existing owners resolve the moved project without bundle-specific paths.

## Archive format

The binary envelope is:

| Field | Encoding |
| --- | --- |
| Magic and format version | 16 bytes |
| Canonical manifest length | little-endian `u64` |
| Manifest checksum | 32 raw SHA-256 bytes |
| Manifest | compact canonical JSON |
| File payloads | exact bytes in sorted manifest-entry order |

Directories are explicit entries with no payload. This preserves empty
directories, which participate in the project owner's directory digest.

Every archive path must be a UTF-8 portable relative descendant. Empty
components, `.`, `..`, absolute roots, backslashes, drive prefixes, control
characters, exact duplicates, ASCII case-only duplicates, and a file used as
another entry's ancestor are rejected. Only ordinary files and directories are
supported. Symbolic links and special filesystem objects fail packing.

The default `BundleLimits` are:

| Limit | Default |
| --- | ---: |
| Manifest | 16 MiB |
| Entries | 100,000 |
| One ordinary file | 64 GiB |
| Total payload | 256 GiB |
| One parsed owner document | 64 MiB |

Rust applications can call `pack_with_limits`, `inspect_with_limits`, or
`unpack_with_limits` with smaller limits. Zero values and values above these
hard ceilings are rejected before owner parsing, manifest allocation, tree
walking, or payload processing. Archive-declared sizes are then checked against
the selected limits before payload processing.

## Determinism and rendering

Packing the same exact project inputs produces identical archive bytes. The
manifest's `render_input_witness` records:

- `neume_live::Project::content_hash`, which excludes snapshot timestamps;
- the exact source digest; and
- a digest over every sorted path, kind, role, length, and file checksum.

Use the witness to verify the render inputs. Audio can still depend on the
application build, plugins, drivers, or an external engine. The test suite
unpacks a fixture outside its original workspace, builds a session from it,
and compares the rendered samples with the original render.

## Rust API

| Function | Contract |
| --- | --- |
| `pack` | Verify owners and stream a deterministic archive with default limits. |
| `pack_with_limits` | Pack with application-selected finite limits. |
| `inspect` | Validate every archive byte and report missing host requirements. |
| `inspect_with_limits` | Inspect with application-selected finite limits. |
| `unpack` | Validate, stage, owner-verify, and publish with default limits. |
| `unpack_with_limits` | Unpack with application-selected finite limits. |

## See also

- [Project specification and lock](./project-specification.md)
- [Project file (`.neume-project`)](./project-format.md)
- [Offline stem rendering](./offline-stems.md)
