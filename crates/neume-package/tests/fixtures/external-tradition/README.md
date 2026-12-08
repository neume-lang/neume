# Native package scaffold

Define the package in `src/package.rs` using the public `neume-package`
contracts. Select it in `ApplicationCompositionRoot` in `src/lib.rs`.
Another application can use the same package definition.
[Package definition](src/package.rs) · [Application assembly](src/lib.rs)

Copy the scaffold and replace the fixture's names, implementation, model
limits, documentation, and provenance. Record the package contract and
review metadata for the model you intend to publish.

From the checkout, run the scaffold as its own workspace.

```console
cargo test --manifest-path \
  crates/neume-package/tests/fixtures/external-tradition/Cargo.toml
```

The parent package tests also compile `src/package.rs` directly. That
checks the definition can use the public interfaces separately from the
application assembly.
