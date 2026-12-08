# neume-panproto

`neume-panproto` defines schemas and codecs for structural identities,
contexts, diagrams, regions, analyses, transform terms, realization
evidence, and package contracts. A diagram round trip preserves the
context and each entity's identity along with its data. For instance, `encode_analysis` and
`decode_analysis` keep the overlay and its provenance together.
Missing, extra, and ill-typed fields are decoding errors.

The round-trip tests are a good starting point for seeing the native
values next to their wire representations.

```sh
cargo test --locked -p neume-panproto --test structural_roundtrip
```

This crate is a workspace dependency. Its codecs use the same Panproto
revision as the rest of Neume. Inspect the current manifests when
linking another schema consumer into that build. Schema encoding and
verification happen off the audio callback.
[Why Panproto?](../../book/src/explanation/why-panproto.md) ·
[Structural value families](../../book/src/reference/structural-system.md)

[MIT license](../../LICENSE)
