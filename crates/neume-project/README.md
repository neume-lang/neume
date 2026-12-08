# neume-project

A Neume project spec lists the sources and other inputs it expects to
find. The lock records what was found, including content hashes and
where each resolved value came from. Use `generate_lock` to resolve
`.neume-spec.toml`, `save_lock` to replace the lock atomically, and
`verify_lock` to check that the inputs still match.

Given a project's spec, the CLI exposes the same steps.

```sh
neume project lock piece.neume-spec.toml
neume project metadata piece.neume-spec.toml --lock piece.neume-lock.json
```

For instance, if a locked module changes, metadata verification reports
the mismatch before an application reads it for playback. Resolution is
local. It can record module and profile roots, assets, adapter
configuration, a Wasm component with its manifest, or requirements on a
native package. A locked package requirement describes which identity,
version, and capabilities to ask the application to supply.

Use this API to inspect project metadata without opening the audio
runtime or activating components. The live runtime stores mutable
mixer, transport, and plugin state in its snapshots.
[Project specs and locks](../../book/src/reference/project-specification.md) ·
[Live project format](../../book/src/reference/project-format.md) ·
[Resolver API](src/lib.rs)

[MIT license](../../LICENSE)
