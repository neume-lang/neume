# Neume Ableton Link provider

To follow a Link session, give `LinkSync` a `RustyLinkProvider`. Peers
share tempo, beat, phase, and optional start and stop intent over the
local network. Build the provider in its GPL-2.0-or-later workspace.
Standard Neume applications build separately from the MIT workspace.
[Ableton Link](https://github.com/Ableton/link)

## Why it is separate

Ableton publishes Link under GPLv2+ or a separate proprietary license. The
provider uses a local fork of `rusty_link` 0.4.9 around Ableton's `abl_link`
wrapper. The fork exposes the Link Audio calls and a persistent sink ID.
Check the upstream license when choosing how to distribute an application
that links the provider. [Ableton's license](https://github.com/Ableton/link/blob/master/LICENSE.md) ·
[Binding API](https://docs.rs/rusty_link/0.4.9/rusty_link/) · [Fork provenance](vendor/rusty-link/README.md)

## Requirements

Use Rust 1.97, a C++17 compiler, CMake 3.14 or newer, and libclang. On Ubuntu,
install the native tools with the commands below. On macOS, use the Xcode
command-line tools and CMake. On Windows, use Visual Studio 2022 with C++
tools, CMake, and LLVM's `libclang`.
[Ableton compiler requirements](https://github.com/Ableton/link#building-link) ·
[Binding build requirements](https://github.com/anzbert/rusty_link#requirements)

```console
sudo apt-get update
sudo apt-get install build-essential cmake libclang-dev
```

## Build and test

Run these commands from the checkout. The `boundary` check identifies
which workspace selects `rusty_link` and checks the root dependency
graph and lock.

```console
./scripts/ableton-link-provider.sh check
./scripts/ableton-link-provider.sh test
./scripts/ableton-link-provider.sh clippy
./scripts/ableton-link-provider.sh boundary
```

## Run the two-peer smoke

Allow local UDP multicast. Then start two processes and ask them to agree
on 137 BPM and a four-beat quantum. Give them up to 20 seconds to finish.

```console
./scripts/ableton-link-provider.sh smoke 137 4 20
```

The peers must discover each other, share start intent, and stay within
0.08 beats of the same phase when sampled at a common Link host time. A
passing run ends with a line of this form.

```text
PASS peers=2 bpm=137.000 quantum=4.000 phase_error_beats=0.001234
```

If discovery times out, check which local interface each process is using
and whether the firewall allows multicast. For your performance network,
repeat the relevant checks with another Link-enabled application.
[Ableton's test plan](https://github.com/Ableton/link/blob/master/TEST-PLAN.md)

## Run the Link Audio localhost smoke

With local UDP multicast allowed, start a publisher and subscriber on the
same machine.

```console
./scripts/ableton-link-provider.sh audio-smoke 20
```

The publisher sends sixteen 125-frame stereo buffers. The subscriber finds
its channel by persistent ID and checks the samples, sequence, and beat
mapping. It also passes the 48 kHz signal through the asynchronous bridge
to render 44.1 kHz output in 64-, 96-, and 80-frame blocks. Look for both
lines below. `startup_packets` counts the probes sent before measurement.

```text
PASS link_audio buffers=16 channel=7e764d2d7a2d6626 peer=75797a7d5f354c61 latency_min_us=1236 latency_max_us=2300 jitter_us=1064 dropouts=0 overflows=0 startup_packets=1
PASS link_audio_bridge input_hz=48000 output_hz=44100 input_frames=2000 output_frames=1504 blocks=19 fill_frames=429 correction_ppm=2000 underruns=0 overruns=0
```

For latency and recovery on your network, use two hosts with independent
clocks. [Link Audio channels and timing](LINK-AUDIO.md)

## Play a stopped structural edit over Link

Disconnect other Link peers and choose a strict stereo profile on an idle
audio output. A loopback output works for this check. The receiving peer
checks the samples regardless of which physical device you select.

```console
cargo run --locked --manifest-path providers/ableton-link/Cargo.toml \
  --example stopped_link_performance -- PROFILE.toml
```

While stopped, the runtime adds a clip on a new track and waits for the
audio callback to commit that revision. The second peer keeps its master
subscription through the edit. After playback starts, it verifies shared
tempo, sounding samples from the new clip, mapped beginning and ending
beats, and the shared stop. The example tags a block with the Link time
captured before rendering it. To estimate device presentation time, take a
separate measurement at the device.

## Install the smoke executable

If you want to run the smoke outside the checkout, install the executable
under a separate prefix.

```console
./scripts/ableton-link-provider.sh install "$HOME/.local/neume-link-gpl"
"$HOME/.local/neume-link-gpl/bin/neume-ableton-link-provider" two-peer
```

If you're integrating Link into an application, link the provider at build
time and pass it to `LinkSync`. The same `PulseClock` can select the internal
clock, MIDI clock, or Link.

```rust,ignore
use std::sync::Arc;

use neume_ableton_link_provider::RustyLinkProvider;
use neume_engine::Transport;
use neume_rt::{LinkProvider, LinkSync, PulseClock};

let provider: Arc<dyn LinkProvider> =
    Arc::new(RustyLinkProvider::new(120.0)?);
let link = Arc::new(LinkSync::with_provider(provider));
let pulse = PulseClock::with_link(Transport::new(), link);
pulse.enable_link()?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

The smoke executable and applications that link this crate use its license.
The standard MIT binaries are packaged apart from the provider.

## Threading contract

A worker owns `AblLink` and its session state. It polls every 4 ms and
publishes a sequence-checked snapshot. `LinkProvider::snapshot` reads it
without a lock or allocation. If the fixed 64-command queue is full, the
control call returns an error. Teardown disables Link and joins the worker
outside audio code. Start requests a quantized beat through Link.

Link Audio shares that `AblLink` instance. The publisher retains its native
sink, channel ID, captured session state, and a preallocated buffer. The
subscriber callback copies into a fixed packet pool and queue for the
application to read. Use `AsyncBridgeConfig` to adapt incoming sample rates
and block lengths. [Ableton's C wrapper contract](https://github.com/Ableton/link/blob/master/extensions/abl_link/include/abl_link.h) ·
[`AblLink` Rust API](https://docs.rs/rusty_link/0.4.9/rusty_link/struct.AblLink.html)

## Link Audio status

Call `RustyLinkProvider::link_audio_availability()` to check availability.
Select the source by its persistent channel ID and attach the stream to the
same Link object as its clock. [Link Audio channels and timing](LINK-AUDIO.md)
