# neume-app

`neume-app` assembles the packages and transforms an application offers when
it opens a `.neu` score. The resulting `ApplicationCompositionRoot` is shared
by parsing, scheduling, and editing code.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

Share one application root between the editor and renderer so both
resolve the same package names. The root installs package definitions in
dependency order under the supplied registry ID.

## Highlights

- The workspace's single application root type.
- Complete `BundledPackage` installations.
- Deterministic dependency-ordered assembly.
- Immutable package registry snapshots.
- A complete caller-injected pattern-transform registry.
- Package-aware ordinary and traced scheduling.
- Revisioned source editing, bounded checkpoints, disk conflicts, and
  separate compiled and sounding revisions.
- Contextual package completions with a shared response for the TUI and
  portable editors.

## Use

Use `BundledPackage::new` for a package with no structural realization adapter.
Use `BundledPackage::with_realization` when the package supplies such an adapter.
Then pass the packages, a `RegistryId`, and a complete
`PatternTransformRegistry` to `ApplicationCompositionRoot::assemble`. The root
can `schedule` or `schedule_traced` a parsed program. The native semantic smoke
below shows the schedule with its transform trace.
[Application assembly](src/lib.rs) · [Example program](examples/semantic_wasm_smoke.rs)

Query `contextual_completion_response` with the registry, parsed program,
and typed cursor context. The response includes package identities, typed
parameters, and bridge requirements. Hosts handle display and insertion.
[Source completion protocol](src/completion.rs)

## Boundaries

The caller supplies the package definitions and transforms. Sharing one root
keeps those choices consistent across the application's operations. Sounding
state and transport remain with the live engine, so the same assembly also
works in tools that never open audio.

## WebAssembly semantic smoke

The same example runs natively and as freestanding WebAssembly. It
parses and highlights the maintained Microhouse and Night Axis scores,
resolves nested imports from a supplied project snapshot, checks a
weighted voice and its transform trace through the application root,
and verifies that a failed edit leaves the sounding revision in place.
The WebAssembly run also checks the syntax-depth diagnostic.

```sh
cargo run --locked -p neume-app --example semantic_wasm_smoke
rustup target add wasm32-unknown-unknown
CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar \
  cargo build --locked -p neume-app --example semantic_wasm_smoke --target wasm32-unknown-unknown
node --input-type=module - <<'JS'
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const artifact = 'target/wasm32-unknown-unknown/debug/examples/semantic_wasm_smoke.wasm';
const module = new WebAssembly.Module(readFileSync(artifact));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const { exports } = new WebAssembly.Instance(module);
const firstPage = () => new Uint8Array(exports.memory.buffer, 0, 65536).slice();
const before = firstPage();
assert.equal(exports.main(0, 0), 0);
assert.deepEqual(firstPage(), before);
JS
```

Use a Clang build with the WebAssembly target enabled. On macOS, the
WASI SDK's `clang` and `llvm-ar` can supply the two paths in the build
command. Cargo targets `wasm32-unknown-unknown`, and the application
module links the same Tree-sitter C runtime used by the native build.
The workspace backports the upstream allocator for that WebAssembly
target. [WASI SDK](https://github.com/WebAssembly/wasi-sdk) ·
[Semantic smoke](examples/semantic_wasm_smoke.rs) ·
[Allocator provenance](../../vendor/tree-sitter-language/README.neume.md)

## Documentation

See the [crate map](../../book/src/reference/crate-map.md) and the
[application root source](src/lib.rs).

[MIT license](../../LICENSE)
