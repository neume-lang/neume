# neume-book-tests

These tests run the Rust examples in the Neume book and check their expected
results.

> **Status:** Neume is prerelease. Documentation examples track the current API
> without compatibility layers.

## Purpose

Edit a book example in its named region in `snippets.rs` or in its tutorial
test. The device guide, for example, includes the `register_device`
snippet that tests the public device registry.
[Book test snippets](tests/snippets.rs) ·
[Register a device](../../book/src/how-to/register-device.md)

## Highlights

- Named source regions included directly by mdBook.
- Executable examples for packages, devices, effects, history, ologs, parsing,
  rendering, and composition.
- End-to-end tutorial contracts for serial, spectral, modal, cyclic, tonal
  jazz, and SATB workflows.
- Drift guards for registry inventories, crate READMEs, and CLI documentation.

## Use

From the checkout, run the Rust tests for the executable examples and mdBook's
own tests for code blocks embedded in the pages.

```console
cargo test -p neume-book-tests
mdbook test book
```

## Boundaries

The ordinary suite exercises the musical construction and assertions. Run the
opt-in artifact tests when you want to write out their MIDI or WAV for listening.

## Documentation

See [Verify the book examples](../../book/src/how-to/verify-book-examples.md)
and the [tutorial index](../../book/src/tutorials/index.md).

[MIT license](../../LICENSE)
