<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/brand/mark-light.svg">
  <img alt="" src=".github/brand/mark-dark.svg" width="88" height="88">
</picture>

<h1>Neume</h1>

[![CI](https://github.com/neume-lang/neume/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/neume-lang/neume/actions/workflows/ci.yml)
[![Book](https://img.shields.io/badge/docs-Neume%20book-405875)](https://neumelang.org/book/)
[![Releases](https://img.shields.io/badge/releases-GitHub-405875)](https://github.com/neume-lang/neume/releases)
[![Rust 1.97](https://img.shields.io/badge/Rust-1.97-813a25)](Cargo.toml)
[![MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Start here](https://neumelang.org/book/tutorials/01-first-sound.html) ·
[Installation](https://neumelang.org/book/how-to/install.html) ·
[How-to guides](https://neumelang.org/book/how-to/index.html) ·
[Reference](https://neumelang.org/book/reference/index.html)

</div>

Neume is a language for composing and performing music. Write notes in a
`.neu` file, or give a package the relationships to realize. For example,
a chord can specify its notes or ask for a voicing on a root in an
instrument's register. Render audio, export MIDI, or launch clips in the
terminal from the same score.
[Musical structure](https://neumelang.org/book/reference/structural-system.html)

## Installation

Use an archive from [GitHub Releases](https://github.com/neume-lang/neume/releases)
if one is available for your platform. It contains both `neume` and
`neume-tui`. To build from a checkout, install Rust 1.97 or newer and
the native prerequisites for your operating system, then run:

```sh
git clone https://github.com/neume-lang/neume.git
cd neume
cargo build --release --locked -p neume-cli -p neume-tui
```

The binaries are in `target/release/`. The install guide also covers
Python, the VS Code extension, and sound device setup.
[Installation and native prerequisites](https://neumelang.org/book/how-to/install.html) ·
[Release targets and checksums](https://neumelang.org/book/reference/release-artifacts.html)

Neume is prerelease software. Check the upgrade guide before opening a project
with a different version. [Upgrade a prerelease installation](https://neumelang.org/book/how-to/upgrade-prerelease.html)

## Quick start

Save this as `hello.neu`. Each entry in the quoted pattern occupies
one beat here. The two `~` entries give the kick a beat of rest
after each hit.

```neume
@bpm 120

percussion drums = kit :default
voice kick on drums = "bd ~ bd ~"
```

```sh
neume play hello.neu --output hello.wav --seconds 2
```

Open `hello.wav` and listen for the kicks at zero and one second. The
command uses an offline renderer. For a checkout build, run
`target/release/neume` or `target/release/neume.exe` on Windows.
[Add a bass part](https://neumelang.org/book/tutorials/02-first-track.html)

## Documentation

| If you want to | Read |
| --- | --- |
| Build a piece one part at a time | [Tutorials](https://neumelang.org/book/tutorials/index.html) and [lesson order](https://neumelang.org/book/tutorials/sequence.html) |
| Solve a task with a score open | [How-to guides](https://neumelang.org/book/how-to/index.html) |
| Look up a language construct, command, or setting | [Feature map](https://neumelang.org/book/reference/feature-map.html), [CLI](https://neumelang.org/book/reference/cli.html), and [TUI](https://neumelang.org/book/reference/tui.html) |
| Play on your hardware or record a take | [Audio profiles](https://neumelang.org/book/reference/audio-profiles.html) and [MIDI routing](https://neumelang.org/book/how-to/route-midi-out.html) |
| Work with another application or share a score | [Host integrations](https://neumelang.org/book/reference/integration-contracts.html), [export](https://neumelang.org/book/how-to/render-to-files.html), and [AT Protocol sharing](https://neumelang.org/book/reference/score-sharing.html) |
| Use Neume in code | [Python API](https://neumelang.org/book/reference/python.html), [Rust crate map](https://neumelang.org/book/reference/crate-map.html), and [application control](https://neumelang.org/book/reference/application-control.html) |
| Work without a mouse, the TUI, or audio | [Nonvisual workflows](https://neumelang.org/book/how-to/use-neume-nonvisually.html) and [accessibility](https://neumelang.org/book/reference/accessibility.html) |

Browse the examples for complete pieces and host fixtures. The
architecture page follows a score from source to sound.
[Examples](examples/README.md) · [Architecture](https://neumelang.org/book/explanation/architecture.html)

## Rust packages

The [crate map](https://neumelang.org/book/reference/crate-map.html) lists the whole workspace.
The foundational Rust packages are the ones designated for crates.io.

| Crate | Use it for |
| --- | --- |
| [`neume-core`](crates/neume-core/README.md) | Musical events, time, patterns, and tuning |
| [`neume-cat`](crates/neume-cat/README.md) | Categories and structure-preserving maps |
| [`neume-hierarchy`](crates/neume-hierarchy/README.md) | Nested rhythmic structure |
| [`neume-bus`](crates/neume-bus/README.md) | Typed routing and device endpoints |
| [`neume-package`](crates/neume-package/README.md) | Declaring and registering musical vocabulary |

## Contributing

To build or test a change, start with [Contributing](CONTRIBUTING.md)
and the [contributor architecture](docs/architecture/README.md).
For a bug or a question, see [Support](SUPPORT.md). Use
[Security](SECURITY.md) for a vulnerability or
[Code of Conduct](CODE_OF_CONDUCT.md) for a conduct concern.

Project decisions, dependency changes, and publication are covered in
[Governance](GOVERNANCE.md), [Dependency policy](DEPENDENCY_POLICY.md),
and [Releases](RELEASING.md).

## License

Neume is distributed under the [MIT License](LICENSE). The optional
[Ableton Link provider](providers/ableton-link/README.md) is a separate
workspace licensed under GPL-2.0-or-later.
