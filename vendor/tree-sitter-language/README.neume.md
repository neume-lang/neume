# Tree-sitter allocator backport

Cargo permits one package with `links = "tree-sitter"` in this workspace,
so Neume and Panproto share the C runtime. Panproto v0.78.0 requires
Tree-sitter 0.26. In its freestanding WebAssembly build, the C allocator's
initial address is zero. The Neume parser reproduced writes into the
first memory page and invalid syntax ranges in a maintained score.

## Upstream sources

The vendored base is the MIT-licensed `tree-sitter-language` 0.1.7 crate
from Tree-sitter commit `470813116b99578956e67abb7138e993833af67a`.
The crates.io archive SHA-256 is
`009994f150cc0cd50ff54917d5bc8bffe8cad10ca10d81c34da2ec421ae61782`.
[Upstream language crate](https://github.com/tree-sitter/tree-sitter/tree/470813116b99578956e67abb7138e993833af67a/crates/language)

`src/wasm_allocator.rs` is the unchanged upstream file from Tree-sitter
0.27.0, commit `6070dbfefd326bd735e5683eb128cc1b57dad0c0`. The source
file SHA-256 is
`e07a802b9492c7bc88ae217e06ce68293b44b8eac39f5283d144d3e3e695a38a`.
Both upstream crates ship the same MIT notice preserved in `LICENSE`.
[Upstream allocator](https://github.com/tree-sitter/tree-sitter/blob/6070dbfefd326bd735e5683eb128cc1b57dad0c0/lib/binding_rust/wasm_allocator.rs)

## Build behavior

For `wasm32-unknown-unknown`, the Rust module supplies the allocator
symbols called by the parser and external scanner. They share Rust's
global allocator. The C file supplies its upstream implementation only
for Emscripten. Native builds use the upstream language wrapper.

Remove the root Cargo patch and this directory when Panproto and Neume
can use a single upstream Tree-sitter release that includes the allocator
fix. Keep the semantic smoke's score, diagnostic, and memory-page checks
when changing the runtime. [Semantic smoke](../../crates/neume-app/examples/semantic_wasm_smoke.rs)

[MIT license](LICENSE)
