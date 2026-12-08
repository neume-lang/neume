# Install and set up

The binary archive contains `neume` and the terminal editor `neume-tui`.
Build from source if no archive matches your machine or version. The
commands below use `0.3.0`. Substitute the version you download.
[GitHub Releases](https://github.com/neume-lang/neume/releases)

## Install a prerelease binary archive

Find the archive and its `.sha256` file for your machine. For instance, an
Apple silicon Mac uses the archive ending in `aarch64-apple-darwin.tar.gz`.
The same release has separate downloads for Python and VS Code.

| Your machine | Archive target |
| --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-gnu` |
| macOS Intel | `x86_64-apple-darwin` |
| macOS Apple silicon | `aarch64-apple-darwin` |
| Windows x86-64 | `x86_64-pc-windows-msvc` |

On Linux, run the following from the download directory. If the checksum
matches, the first command reports `OK`. Continue with the remaining
commands once you see that result.

```console
sha256sum --check neume-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256
tar -xzf neume-0.3.0-x86_64-unknown-linux-gnu.tar.gz
mkdir -p ~/.local/bin
install neume-0.3.0-x86_64-unknown-linux-gnu/bin/neume ~/.local/bin/
install neume-0.3.0-x86_64-unknown-linux-gnu/bin/neume-tui ~/.local/bin/
```

On macOS, use `shasum` for the first command. If you have an Intel Mac,
substitute `x86_64-apple-darwin` in the paths and filenames.

```console
shasum -a 256 -c neume-0.3.0-aarch64-apple-darwin.tar.gz.sha256
tar -xzf neume-0.3.0-aarch64-apple-darwin.tar.gz
mkdir -p ~/.local/bin
install neume-0.3.0-aarch64-apple-darwin/bin/neume ~/.local/bin/
install neume-0.3.0-aarch64-apple-darwin/bin/neume-tui ~/.local/bin/
```

On Windows, run the first command in PowerShell and compare the digest with
what's in the `.sha256` file. If they match, expand the archive and add its
`bin` directory to `PATH`.

```powershell
Get-FileHash -Algorithm SHA256 neume-0.3.0-x86_64-pc-windows-msvc.zip
Expand-Archive neume-0.3.0-x86_64-pc-windows-msvc.zip
```

With the installation directory on `PATH`, open a new terminal and run
`neume --version` and `neume-tui --version`. Both should give the version you
chose. If either command still reports an earlier version, look for an older
installation earlier on `PATH`.

For one archive, the adjacent checksum is enough. When downloading several
kinds of asset, you can use their entries from `SHA256SUMS`.
[Checksum contract](../reference/release-artifacts.md#checksum-contract)

## Prerequisites

For a source build, install Git, Rust 1.97 or newer, and a native compiler.
On macOS, run `xcode-select --install`. On Debian or Ubuntu, install
`build-essential`, `pkg-config`, and `libasound2-dev`. On Windows, use the
Visual Studio Build Tools with the **Desktop development with C++** workload.
[Rust toolchain installation](https://rustup.rs)

Live audio uses the host's sound system. The setup depends on your machine.
CoreAudio on macOS, ALSA or PipeWire on Linux, and WASAPI on Windows. The WAV
check below works without opening an audio device. If you're building the
Python bindings or packaging the extension, you'll also need Python 3.10 or
newer or Node.js 22 and npm, respectively.

## Build applications from source

```console
git clone https://github.com/neume-lang/neume
cd neume
cargo build --release --locked -p neume-cli -p neume-tui -p neume-lsp
```

Cargo's current feature graph selects the grammars and Panproto dependencies.
The first build compiles them and later builds reuse those artifacts.
Keep `Cargo.lock` from the checkout so `--locked` uses the pinned dependencies.

| Program | Unix path | Windows path |
| --- | --- | --- |
| CLI | `target/release/neume` | `target\release\neume.exe` |
| Terminal editor | `target/release/neume-tui` | `target\release\neume-tui.exe` |
| Language server | `target/release/neume-lsp` | `target\release\neume-lsp.exe` |

Run `--version` on the CLI and TUI at these paths. You can then copy them into
a directory on `PATH` so the commands below work from anywhere. You can leave
the language server in the checkout. The published VS Code extension has its
own packaged server.

## Smoke test

Render a WAV to test your installation before configuring live audio.
The archive includes `share/neume/rehearsal/first-sound.neu`.
If you built from source, `examples/book/foundations/01-first-sound.neu`
works for this check. Substitute the path to the file you have.

```console
neume parse /path/to/first-sound.neu
neume play /path/to/first-sound.neu --output neume-first-sound.wav --seconds 1
```

The first command should finish without a parser error. Open the WAV from
the second and listen for the kick. Once that works, make a profile for
live playback and swap the output flags for `--audio-profile`.

```console
neume play /path/to/first-sound.neu --audio-profile studio.toml
```

Ctrl-C stops live playback. If the WAV worked but live playback fails,
check the selected output and rate against `neume play --list-devices --json`.
[Play through the built-in synth](play-with-builtin-synth.md)

## Install the Python wheel

Use a Python environment with version 3.10 or newer. On Windows, activate
it with `.\.venv\Scripts\Activate.ps1` in place of the `source` line.

```console
python -m venv .venv
source .venv/bin/activate
python -m pip install --pre "neume==0.3.0"
python -c "import neume; print(neume.__file__)"
python -c "from importlib.metadata import version; print(version('neume'))"
```

The printed import path should point into your environment, and the version
should match the one you asked for. If it points into a source checkout,
change directories and check again. A stale editable install can also account
for that path.

The wheels use the Python 3.10 stable ABI. Choose the actual wheel filename
for Linux x86-64, macOS universal2, or Windows x86-64 if you have a wheel from
the release. Verify it against `SHA256SUMS` and install the local file with
`python -m pip install ./FILENAME.whl`. The release matrix tests Python 3.10
and 3.14. [Python wheel matrix](../reference/release-artifacts.md#python-wheel-matrix)

To work on the bindings from a checkout, use Maturin in the environment and
run the Python suite there.

```console
python -m pip install "maturin>=1.8,<2" "pytest>=8,<10"
maturin develop -m crates/neume-py/Cargo.toml
python -m pytest crates/neume-py/tests
```

## Install the VS Code extension

Use VS Code 1.91 or newer and choose the VSIX for the machine running the
editor. It includes a matching `neume-lsp`. Leave `neume.server.path` empty
to use that server. [Install and check the extension](install-vscode-extension.md)

## Shell completions and manual pages

You can save the generated completions to a file, then install it in the
completion directory for your shell. For manual pages, put the generated
`.1` files in a directory on your man path.

```console
neume completions zsh > _neume
neume completions bash > neume.bash
neume man --dir ./man1
```

## Common installation issues

| What you see | Where to look |
| --- | --- |
| The macOS linker can't find CoreAudio. | Check that the Xcode command-line tools are installed. |
| Linux can't open an ALSA device. | Check that your user can access the selected device and that the profile matches the device catalog. |
| The source build reports an unavailable dependency. | Check the Rust version and keep the checkout's `Cargo.lock`. The workspace pins Panproto by tag. |
| `pip` can't find the requested version or wheel. | Check which versions are published, the Python version, and your platform against the wheel matrix. |
| The editor can't start its server. | Check that the VSIX target matches the editor host and `neume.server.path` is empty. |

[Your first sound](../tutorials/01-first-sound.md) ·
[Upgrade a prerelease installation](upgrade-prerelease.md) ·
[Release artifacts and Rust crates](../reference/release-artifacts.md)
