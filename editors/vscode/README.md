# Neume for VS Code

Open a `.neu` file in VS Code 1.91 or later for highlighting,
diagnostics, completion, and formatting. The extension bundles the
`neume-lsp` server from the same release.

## Language features

Hover over a local binding to see its inferred type and identity.
Completion shows local names and installed package components. The server
also supports go to definition, references, rename, semantic highlighting,
and canonical formatting. It uses the same language and package registry
as the Neume CLI.

If a score has a problem, look in **Problems** for the compiler's message
and its `Help:` suggestion. For instance, try removing a closing quote,
then undo the edit after you've checked the diagnostic. The language
configuration, TextMate grammar, and `neume Dark` theme ship with the same
extension.

## Install a packaged VSIX

Pick the archive for the machine that runs the extension. If you are
connected to a remote editor host, check that host's platform and architecture.

| Host | VSIX suffix |
| --- | --- |
| Linux x86-64 | `linux-x64` |
| macOS Intel | `darwin-x64` |
| macOS Apple silicon | `darwin-arm64` |
| Windows x86-64 | `win32-x64` |

Download the VSIX and `SHA256SUMS` from the same GitHub Release. Check the
file's digest with `sha256sum` on Linux, `shasum -a 256` on macOS, or
`Get-FileHash -Algorithm SHA256` on Windows. Once it matches, install from
the Command Palette with `Extensions: Install from VSIX...`, or run this
in a terminal. Substitute the version and suffix you downloaded.

```console
code --install-extension neume-0.1.0-darwin-arm64.vsix
```

For a version available in the Marketplace, VS Code selects the archive
for your host automatically.

```console
code --install-extension aaronstevenwhite.neume
```

Reload VS Code and open a `.neu` file. Look for `Neume: Ready` in the status
bar. If you see `Neume: Failed`, open the language server output and check
that the packaged binary is for the host that runs the extension.
[Release artifacts](https://github.com/neume-lang/neume/blob/main/book/src/reference/release-artifacts.md)

## Build and install from a checkout

Use Rust 1.97 or newer, Node.js 22, and npm. Build the language server
and editor client from the same checkout. These commands target Apple
silicon.

```console
cargo build --release --locked -p neume-lsp
mkdir -p editors/vscode/server
cp target/release/neume-lsp editors/vscode/server/neume-lsp
cd editors/vscode
npm ci
npm test
npm run package -- --target darwin-arm64 --out dist/neume-0.1.0-darwin-arm64.vsix
code --install-extension dist/neume-0.1.0-darwin-arm64.vsix
```

On Windows, copy `target\release\neume-lsp.exe` to
`editors\vscode\server\neume-lsp.exe` and use `--target win32-x64`. If the
package command stops at the server check, confirm the binary is in `server/`
and can run on the target you chose.

## Commands

| Command Palette entry | When to use it |
| --- | --- |
| `Neume: Show Package Help` | Read a package contract from the current server's registry. Try `org.neume.tonal.western`. |
| `Neume: Describe Language Server Status` | Read starting, ready, stopped, or failed in an editor notification. |
| `Neume: Show Language Server Output` | Find startup or protocol messages. |
| `Neume: Restart Language Server` | Start a new server after inspecting a failure. |

[Keyboard and accessibility workflows](https://github.com/neume-lang/neume/blob/main/book/src/reference/accessibility.md)

## Settings

Leave `neume.server.path` empty to run the bundled server. When developing
against a server you built yourself, set it to that binary's absolute path,
a path relative to the first active workspace, or a path using
`${workspaceFolder}` or `~`. You can set `neume.server.arguments` and
`neume.server.environment` for that process.

Use `neume.trace.server` to choose `off`, `messages`, or `verbose` protocol
tracing. The client restarts when you change a server setting. For a failed
startup, check the notification and the Neume output channel.

## Upgrade

Install the VSIX from the same prerelease as your other Neume tools. Clear
an older `neume.server.path` override to use the bundled server, then reload
VS Code and check for `Neume: Ready` again.

```console
code --install-extension neume-0.1.0-darwin-arm64.vsix --force
```

[Upgrade Neume](https://github.com/neume-lang/neume/blob/main/book/src/how-to/upgrade-prerelease.md)

## Syntax and theme scopes

TextMate highlights the lexical forms in `.neu` files, including directives,
operators, and mini-notation. The language server can refine that highlighting
using the token's context. To use the palette shared with the terminal
editor, select `neume Dark` through `Preferences: Color Theme`.

[Language server reference](https://github.com/neume-lang/neume/blob/main/book/src/reference/language-server.md) · [MIT license](LICENSE)
