# neume-lsp

`neume-lsp` provides diagnostics, completion, hover, definitions, references,
rename, formatting, and semantic tokens over the Language Server Protocol.
It uses the same parser, source identities, and package contracts as the CLI.

The VS Code extension normally starts the matching bundled server. For a
different editor, launch the binary as a child process and send
`Content-Length`-framed LSP messages on standard input and output. You can
check which binary you have before opening a protocol session.

```sh
cargo run --locked -p neume-lsp -- --version
```

Use `neume/packageHelp` for package contract help. For definition lookup
into unopened modules, send `neume/projectMetadata` with a verified lock.
The server can then index the declared module roots. A metadata request
without a lock clears that derived index. A failed or stale replacement
leaves the previous index in place.

Locked component entries advertise metadata. Bounded activation and
audio playback belong to the application that consumes the score. The
server ships with the editor extension, and you can build it from a
checkout for another client.
[Language server requests](../../book/src/reference/language-server.md) ·
[VS Code installation](../../book/src/how-to/install-vscode-extension.md) ·
[Accessibility](../../book/src/reference/accessibility.md)

[MIT license](../../LICENSE)
