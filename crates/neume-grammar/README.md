# neume-grammar

`neume-grammar` gives tree-sitter the parser and highlighting queries for
`.neu` source.

> **Status:** Neume is prerelease. Source syntax may change without
> compatibility parsers.

## Purpose

Configure tree-sitter with `LANGUAGE` and apply `HIGHLIGHTS_QUERY` to
highlight the resulting nodes. Cargo compiles the checked-in C parser.
Regenerate it after editing `grammar.js`.

## Highlights

- Generated C parser exposed as a Rust `LANGUAGE` constant.
- Canonical `grammar.js` source and highlight queries.
- Coverage for declarations, expressions, mini-notation, and ergonomic syntax.
- Integration with Panproto's music-grammar registry.

## Use

Use this from a Rust project that depends on `tree-sitter` and on this
workspace crate. The parser should recognize the tempo directive without
an error node.

```rust
let mut parser = tree_sitter::Parser::new();
parser.set_language(&neume_grammar::LANGUAGE.into()).unwrap();
let tree = parser.parse("@bpm 120\n", None).unwrap();
assert!(!tree.root_node().has_error());
```

Run `cargo test -p neume-grammar` after regenerating the parser.
[Parser tests](src/lib.rs) · [Grammar source](grammar.js)

## Boundaries

Use the syntax tree for editing and highlighting. To resolve names, check
semantics, format source, or schedule the score, use `neume-dsl`.

## Documentation

See [Rebuild the grammar](../../book/src/how-to/rebuild-grammar.md) and the
[grammar reference](../../book/src/reference/grammar.md).

[MIT license](../../LICENSE)
