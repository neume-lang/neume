# Upgrade a prerelease installation

Neume's language, APIs, and project formats can change between
prereleases. Record your installed versions and save your work before
replacing the CLI, TUI, Python package, or editor extension. Substitute
your target tag and filenames for the `0.1.0` examples.
[GitHub Releases](https://github.com/neume-lang/neume/releases)

## Before upgrading

Write down what you have installed. Run the commands for the tools you use.

```console
neume --version
neume-tui --version
python -c "from importlib.metadata import version; print(version('neume'))"
code --list-extensions --show-versions
```

The extension ID is `aaronstevenwhite.neume`. Read the target version's
release notes. Commit your `.neu` files and external package definitions,
and make a copy of any project snapshots and recorded assets you want to
keep. If you use interchange formats such as MIDI, you can also take an
export before upgrading. Some Neume-specific structure may be lost in an
export. [Render or export a score](render-to-files.md)

## Verify the downloaded artifacts

Keep `SHA256SUMS` with the files you downloaded. Check the exact filenames
you have. On Linux, for instance, an x86-64 archive would use this command.

```console
grep '  neume-0.1.0-x86_64-unknown-linux-gnu.tar.gz$' SHA256SUMS |
  sha256sum --check -
```

On macOS, use `shasum -a 256 -c -` after the pipe with the appropriate
archive line. On Windows, compare PowerShell's output from `Get-FileHash
-Algorithm SHA256` to the digest in that file's manifest line. The matching
archive also has a `.sha256` file for an individual download. If the digest
differs, fetch a fresh copy and check it again before installing.
[Checksum contract](../reference/release-artifacts.md#checksum-contract)

## Replace the CLI and TUI together

Extract the archive and update both programs from its `bin` directory. Use
the same install directory that's already on `PATH`. For instance, if you
used `~/.local/bin` for your Apple silicon installation, run these commands.

```console
install neume-0.1.0-aarch64-apple-darwin/bin/neume ~/.local/bin/
install neume-0.1.0-aarch64-apple-darwin/bin/neume-tui ~/.local/bin/
neume --version
neume-tui --version
```

On Windows, replace both `.exe` files and open a new terminal. If either
version is still the old one, check which executable your shell found first.
[Install from an archive](install.md#install-a-prerelease-binary-archive)

## Upgrade Python

Activate the environment in which you use Neume, or make a fresh one if the
old environment has an editable build. Check the installed version after
upgrading.

```console
python -m pip install --pre --upgrade --no-cache-dir "neume==0.1.0"
python -c "from importlib.metadata import version; print(version('neume'))"
```

These wheels use the Python 3.10 stable ABI. If the version or import path
seems wrong, check which Python you ran the command with.
[Install and check the wheel](install.md#install-the-python-wheel)

## Upgrade the editor extension

Install the VSIX for the machine that runs VS Code. The VSIX contains its
matching language server. If the version is listed in the Marketplace, you
can also update it there.

```console
code --install-extension neume-0.1.0-darwin-arm64.vsix --force
```

Reload VS Code with `neume.server.path` empty to use the bundled server. Open
a `.neu` file and check the startup log in `Neume: Show Language Server
Output`. Then try a diagnostic or a package lookup in the updated file.
[Check editor features](install-vscode-extension.md#verify-editor-intelligence)

## Upgrade a source checkout

Keep uncommitted work saved before checking out a tag. Use its lockfile and
rebuild the CLI, TUI and language server from that tree.

```console
git fetch --tags
git checkout v0.1.0
cargo build --release --locked -p neume-cli -p neume-tui -p neume-lsp
```

Replace your installed binaries from this build. If you package your own
extension, package the native server and JavaScript client from this checkout.

## Rebuild external Rust packages

Update the Neume versions in your package manifest, regenerate its lockfile,
and adapt the calls to any changed interfaces. The package contract tests
should pass against the new dependencies before you use the package with a
score. [Public Rust crates](../reference/release-artifacts.md#public-rust-crates)

## Validate owned sources

If the new release uses a different grammar, preview your source migration
before rendering. [Migrate score source](migrate-source.md)

Start with a score you know well. Parse it, then render it or play it and
check the relevant parts of its structure. Compare the rendered notes and timing with the previous version,
especially where the score uses package realizers.

```console
neume parse piece.neu
neume play piece.neu --output upgraded.wav --seconds 10
```

Repeat for the sources you use. If a file fails to parse, update the
reported declaration and check its result. If you can't open a saved
snapshot, reinstall the previous version long enough to open it and
retrieve the source and any interchange files you need. Then reconstruct
it at the target version. [Project format reference](../reference/project-format.md)

## Roll back

Reinstall the earlier versions you recorded and restore the matching sources,
projects and assets. If you report a regression, include both versions, the
platform, the smallest example that still fails, and the diagnostic or
unexpected musical result you observed.

[Install and set up](install.md) · [Release artifacts](../reference/release-artifacts.md)
