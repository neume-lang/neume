# WIT guest scaffolds and rejection fixture

Start with one of these guests when writing a component for
`neume:ext/transform@1.0.0`. The host tests build the same WAT and activate
it through the public API. Each working guest has a TOML manifest that
names the capabilities you can ask the host to call.

## Transform scaffold

`transpose.wat` accepts Neume's request bytes through `apply` and returns
encoded events. The name `wasm-transpose` comes from `manifest.toml` in this
directory. To build the component from the checkout, run the following command.

```console
wasm-tools parse \
  crates/neume-ext/tests/fixtures/transpose.wat \
  -o transpose.wasm
```

## Stateful generator scaffold

`generator.wat` also exposes `unfold`. It advances a one-byte state and
emits a note for each requested slice. Use `generator-manifest.toml` when
you want both capabilities.

```console
wasm-tools parse \
  crates/neume-ext/tests/fixtures/generator.wat \
  -o generator.wasm
```

Put the built component and its manifest in a version 2 project
specification. Generate the lock and pass both files to
`ExtensionHost::activate_locked_project`. The host bounds resource use and
validates returned events. The guest works from its inputs and state,
with an empty host import set. [Project activation](../../README.md)

## Test-only rejection fixture

The host uses `loop.wat` to check fuel exhaustion. Use `transpose.wat` or
`generator.wat` as the starting point for a component you plan to call.
