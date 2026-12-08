# Release artifacts

Use these tables to choose the archive, wheel, or extension for your machine.
Match the tag, Rust packages, Python wheel, and VS Code extension by
version. [GitHub Releases](https://github.com/neume-lang/neume/releases)

## Canonical channels

| Surface | Canonical channel | Artifact |
| --- | --- | --- |
| CLI and TUI | GitHub Releases | Target-specific archive containing both binaries |
| Python | PyPI | Python 3.10 stable ABI wheel |
| VS Code | VS Code Marketplace | `aaronstevenwhite.neume` extension |
| Rust foundations | Crates.io | Public foundational library crates |
| Book and Python API | GitHub Pages | Static documentation site |

Install the CLI and TUI from the same GitHub Release archive. Use crates.io
for the foundational Rust libraries.

## Supported release hosts

The release matrix builds and installs artifacts for these targets.

| Surface | Supported host |
| --- | --- |
| CLI and TUI | Linux x86-64, macOS Intel, macOS Apple silicon, Windows x86-64 |
| Python | Linux x86-64, macOS Intel and Apple silicon, Windows x86-64 |
| VS Code | Linux x86-64, macOS Intel, macOS Apple silicon, Windows x86-64 |
| VS Code version | 1.91 or newer |
| Python version | 3.10 or newer, with release tests on 3.10 and 3.14 |
| Source build | Rust 1.97 or newer |

On another target, try building from source with the dependencies for
that platform. [Source installation](../how-to/install.md#build-applications-from-source)

## Native archive matrix

| Operating system | Architecture | Rust target | Format |
| --- | --- | --- | --- |
| Linux | x86-64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| macOS | Intel | `x86_64-apple-darwin` | `.tar.gz` |
| macOS | Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| Windows | x86-64 | `x86_64-pc-windows-msvc` | `.zip` |

An archive is named:

```text
neume-VERSION-TARGET.EXTENSION
```

Its top-level directory contains:

```text
neume-VERSION-TARGET/
├── bin/
│   ├── neume
│   └── neume-tui
├── share/neume/rehearsal/
│   ├── project.neume-spec.toml
│   ├── first-sound.neu
│   ├── extensions/
│   ├── audio/
│   ├── open-engine/
│   └── provenance.json
├── LICENSE
├── LICENSE.cpal
└── README.md
```

Windows binary names end in `.exe`. `LICENSE.cpal` contains the license
for the native audio backend included in these binaries.

Every archive has an adjacent `.sha256` file. The release also contains
`SHA256SUMS`, which covers every attached archive, wheel, VSIX, documentation
bundle, Rust package archive, and adjacent checksum file.

The rehearsal directory contains sample inputs in the ordinary project,
source, profile, and extension formats. Its `provenance.json` records the
repository source, installed path, MIT license, purpose, and SHA-256 digest
for each file.

## Python wheel matrix

| Platform tag family | Architecture | Minimum Python |
| --- | --- | --- |
| manylinux 2014 | x86-64 | 3.10 |
| macOS universal2 | Intel and Apple silicon | 3.10 |
| Windows | x86-64 | 3.10 |

The extension module uses Python's `abi3` stable ABI with Python 3.10 as the
minimum. Release construction installs the built wheels and runs the Python
suite on Python 3.10 and Python 3.14 across all three operating systems.

Wheel filenames follow Python's standard convention, for example:

```text
neume-0.1.0-cp310-abi3-PLATFORM.whl
```

Maturin and the wheel repair tooling generate the platform tag. Copy the
wheel's filename from PyPI or the GitHub Release.

## VS Code artifact

The VSIX is named:

```text
neume-VERSION-EDITOR-TARGET.vsix
```

It contains the language declaration, language configuration, TextMate
grammar, theme, license, bundled language client, and native `neume-lsp`
binary. The editor targets are `linux-x64`, `darwin-x64`, `darwin-arm64`, and
`win32-x64`.

The release check extracts each VSIX and starts the packaged server on
its target platform. VS Code Marketplace installs the target-specific
package for the selected extension version.

## Public Rust crates

The public foundational set is:

- `neume-core`;
- `neume-cat`;
- `neume-hierarchy`;
- `neume-bus`;
- `neume-package`.

The release checks rebuild these libraries in dependency order from their
generated registry manifests. Use crates.io in your own manifest. You can
also verify the corresponding `.crate` files attached to the GitHub
Release. [Crate map](crate-map.md)

## Documentation

The site links to the book at `/book/`. Native releases also publish the
Python API reference for the installed wheel at `/book/python-api/`.

The book and Python reference are attached to the GitHub Release as
`neume-VERSION-documentation.tar.gz`.

To read either offline, verify the archive with its adjacent checksum,
then extract it. Open `book/index.html` for the book or
`book/python-api/index.html` for the API reference.

## Checksum contract

Use an adjacent checksum when downloading one native or documentation archive:

```console
sha256sum --check neume-0.1.0-x86_64-unknown-linux-gnu.tar.gz.sha256
```

Use `SHA256SUMS` when mirroring all assets. If only some assets are present,
filter the manifest to exact filenames before checking it. A complete-manifest
check correctly fails when other assets are absent.

On macOS, use `shasum -a 256 -c`. On Windows, use
`Get-FileHash -Algorithm SHA256` and compare the result with the manifest.
The local digest must match the one published with that artifact.

## Installed-artifact verification

The release checks install the archive, wheel, and VSIX into temporary
locations on each supported host. They run first sound, the TUI,
offline rendering, audio-profile inspection, and sandboxed Wasm
activation with the installed tools. Linux also checks the public crate
archives and the documentation bundle, then renders an exported score
with Csound. The reports identify the full commit and the checksum
manifest, so you can compare the tested inputs with a published release.
[Release procedure](https://github.com/neume-lang/neume/blob/main/RELEASING.md)

## Prerelease compatibility

The GitHub release notes describe changes from the previous tag.
Language syntax, Rust and Python APIs, Panproto schemas, project files,
external package contracts, and editor integration can change between
prereleases. Install one version across the surfaces you use, then follow
the upgrade guide to check existing source files and projects.
[Upgrade a prerelease installation](../how-to/upgrade-prerelease.md)

## See also

- [Install and set up](../how-to/install.md)
- [Upgrade a prerelease installation](../how-to/upgrade-prerelease.md)
- [Install the VS Code extension](../how-to/install-vscode-extension.md)
