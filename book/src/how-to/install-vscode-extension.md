# Install the VS Code extension

The extension gives VS Code highlighting, formatting, and diagnostics for
`.neu` files. A *VSIX* is an extension archive. Each Neume VSIX includes an
editor client and a `neume-lsp` server built for the same platform, along
with the `neume Dark` theme. You need VS Code 1.91 or newer.

## Choose the artifact

Match the suffix to the machine that runs the extension. If VS Code is
connected to a remote workspace, check the architecture of that host.

| Machine | VSIX suffix |
| --- | --- |
| Linux x86-64 | `linux-x64` |
| macOS Intel | `darwin-x64` |
| macOS Apple silicon | `darwin-arm64` |
| Windows x86-64 | `win32-x64` |

Choose a release with a file for your machine or build from a checkout.
[GitHub Releases](https://github.com/neume-lang/neume/releases)

## Install a release artifact

If the version you want is on the VS Code Marketplace, search for
`aaronstevenwhite.neume`. VS Code picks the corresponding package. You can
also run `code --install-extension aaronstevenwhite.neume` in a terminal.

To install a specific release by hand, download its VSIX and `SHA256SUMS`.
The commands below use the `0.2.0` Apple silicon VSIX. Substitute the
version and platform suffix from your download.

```console
grep '  neume-0.2.0-darwin-arm64.vsix$' SHA256SUMS |
  shasum -a 256 -c -
```

On Linux, use `sha256sum --check -` after the pipe. On Windows, run
`Get-FileHash -Algorithm SHA256` on the VSIX and compare the result with
the manifest line. When the checksum matches, install the file.

```console
code --install-extension neume-0.2.0-darwin-arm64.vsix
```

If you prefer the editor, use `Extensions: Install from VSIX...` in the
Command Palette. Leave `neume.server.path` empty so the client starts the
server it came with.

## Build from a checkout

Use Rust 1.97 or newer, Node.js 22 and npm. Build the server from the same
checkout as the client, then package it for the machine you built on. The
commands below target Apple silicon.

```console
cargo build --release --locked -p neume-lsp
mkdir -p editors/vscode/server
cp target/release/neume-lsp editors/vscode/server/neume-lsp
cd editors/vscode
npm ci
npm test
npm run package -- --target darwin-arm64 --out dist/neume-0.2.0-darwin-arm64.vsix
code --install-extension dist/neume-0.2.0-darwin-arm64.vsix
```

On Windows, put `target\release\neume-lsp.exe` at
`editors\vscode\server\neume-lsp.exe`, then use `--target win32-x64`.
If packaging reports a missing server, check the filename in `server/`
before rerunning the package command. That command builds and tests the
client before it writes the VSIX.

## Verify editor intelligence

Open a `.neu` file. The text in the status bar should say `Neume: Ready`.
If you want the state in a notification, run `Neume: Describe Language Server
Status` from the Command Palette. It reports starting, ready, stopped, or
failed. Run `Neume: Show Language Server Output` to see what happened during
startup. `Neume: Restart Language Server` restarts it without reloading VS Code.

Remove a closing quote to test diagnostics, then undo the edit. The Problems
view should report the diagnostic and its `Help:` line. With valid source,
run `Format Document`, hover on a local definition to see its type and
stable identity, and invoke completion to check local names and package
components. For a package lookup, run `Neume: Show Package Help` and enter
`org.neume.tonal.western`. [Accessibility and assistive-technology checks](../reference/accessibility.md)

## Configure a development server

If you're working on the server itself, you can point the extension at the
binary you built. The path below is relative to the active workspace.

```json
{
  "neume.server.path": "${workspaceFolder}/target/release/neume-lsp",
  "neume.trace.server": "messages"
}
```

You can also use an absolute path or one starting with `~`. Use
`neume.server.arguments` and `neume.server.environment` for the server's
arguments and environment. Changing a server setting restarts the client.
Clear the path when you want to check the server that ships in the VSIX.

## Upgrade

Install the VSIX for the same prerelease as your CLI and TUI, then reload
VS Code and check `Neume: Ready` again. With the default server path, the
extension and server update together.

```console
code --install-extension neume-0.2.0-darwin-arm64.vsix --force
```

[Upgrade a prerelease installation](upgrade-prerelease.md)

## Editors other than VS Code

For another LSP client, point it at `neume-lsp` over standard input and
output. For parsing and highlighting through tree-sitter, use the grammar
in `crates/neume-grammar`. Package help and server controls are commands in
the VS Code client. [Language server reference](../reference/language-server.md) ·
[Rebuild the tree-sitter grammar](rebuild-grammar.md)
