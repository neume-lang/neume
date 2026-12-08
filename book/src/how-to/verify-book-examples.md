# Verify the book's executable examples

After editing an example, run the command printed in its lesson. The
commands here use `examples/book/foundations/01-first-sound.neu`.
Substitute the path to the example you edited.

## Check one file through the CLI

```console
cargo run --locked -p neume-cli -- parse examples/book/foundations/01-first-sound.neu
cargo run --locked -p neume-cli -- play examples/book/foundations/01-first-sound.neu \
  --output /tmp/neume-book-example.wav --seconds 4
```

For this example, listen for the alternating kick and rest. If
`parse` reports an error after reading the syntax, look at the
diagnostic for the name or value that scheduling couldn't resolve.
`parse --json` gives you the parsed tree before scheduling.

## Run the executable-documentation contract

```console
cargo test --locked -p neume-dsl --test book_examples
cargo test --locked -p neume-book-tests
```

The first suite checks that the tutorials point to the canonical
programs, that the programs parse and survive a source round trip,
and that the CLI can schedule them. The second suite runs the included
Rust snippets and checks properties of the tutorial scores. The serial study,
for example, checks the authored row against the MIDI output.

## Add a canonical example

Give the complete program a file under `examples/book/<tutorial>/`.
Link to that file when it's a checkpoint or a full score. Use an mdBook
include when the reader needs to see it on the page. Short inline edits
can stay in the tutorial with the surrounding instructions.

The Rust snippets use named regions in `crates/neume-book-tests/tests/snippets.rs`.
Edit the region there so the code the reader sees is the code the test runs.

## Build the mdBook

```console
cargo install --locked --version 0.5.4 mdbook
cargo install --locked --version 0.10.0 mdbook-katex
cargo install --locked --version 0.5.3 mdbook-bib
mdbook test book
mdbook build book
```

Open the page in `book/book/` and read it with the includes expanded.
If the build reports a missing include, resolve the path from the
Markdown file's directory and check the optional region name.
[Contributor checks](https://github.com/neume-lang/neume/blob/main/CONTRIBUTING.md)
