# Synchronize through Ableton Link

Applications in a *Link session* share tempo and beat phase over a local
network. Peers can join and leave independently and can share start and
stop intent. A Rust application that embeds Neume can add Link with the
separate GPL-2.0-or-later provider. The standard Neume binaries use the
MIT license.
[Ableton Link](https://ableton.github.io/link/)

Link is available from Live 9.6, and Link Audio from Live 12.4. If you only
want to send play and stop from Live, try the Max for Live patch.
[Link compatibility](https://help.ableton.com/hc/en-us/articles/209776125-Link-features-and-functions-FAQ) ·
[Link Audio compatibility](https://help.ableton.com/hc/en-us/articles/25425913328924-Link-Audio-FAQ) ·
[Live transport patch](control-neume-from-ableton-live.md)

## Prepare a build host

From the checkout, check the two dependency graphs before building. This
checks that `rusty_link` stays out of the default MIT graph and belongs to
the separately licensed provider.

```console
./scripts/ableton-link-provider.sh boundary
```

Building the provider needs Rust 1.97, CMake 3.14 or newer, libclang, and a
C++17 compiler. On Ubuntu, install `build-essential`, `cmake`, and
`libclang-dev`. [Link build requirements](https://github.com/Ableton/link#build-requirements)

## Build the provider

```console
./scripts/ableton-link-provider.sh check
./scripts/ableton-link-provider.sh test
./scripts/ableton-link-provider.sh clippy
```

The provider has its own lockfile. Its fork of `rusty_link` 0.4.9 exposes
Link Audio and persistent sink identity. If you need to see the changes
against the upstream library, use the fork's README.
[`rusty_link` source and provenance](https://github.com/neume-lang/neume/blob/main/providers/ableton-link/vendor/rusty-link/README.md)

## Verify two real peers

Start two Link peers at 137 BPM.
The second argument below is the number of beats in a quantum, which the
peers use when they compare phase. The last value is the timeout in seconds.

```console
./scripts/ableton-link-provider.sh smoke 137 4 20
```

`PASS` means the two peers discovered each other, agreed on tempo and shared
playing intent, and kept the cross-peer phase error within 0.08 beats for
600 ms. The check compares phase at a common Link host-clock time. If the
smoke times out during discovery, check that UDP multicast is allowed and
both processes can use the same active network interface.

## Wire the existing abstraction

Pass the provider to `LinkSync`. Use `PulseClock` to select Link, MIDI
clock, or internal time as the beat authority.

```rust,ignore
use std::sync::Arc;

use neume_ableton_link_provider::RustyLinkProvider;
use neume_engine::Transport;
use neume_rt::{LinkProvider, LinkSync, PulseClock};

let provider: Arc<dyn LinkProvider> =
    Arc::new(RustyLinkProvider::new(128.0)?);
let link = Arc::new(LinkSync::with_provider(provider));
let pulse = PulseClock::with_link(Transport::new(), link);

pulse.set_quantum(4.0);
pulse.enable_link()?;
```

Read `PulseSource::sample` or `LinkSync::snapshot` for accepted state. The
control calls are asynchronous. When the 64-entry provider queue is full,
you get an error and audio work continues.

<a id="understand-what-is-and-is-not-installed"></a>
## Install the smoke executable

If you need the acceptance executable outside the checkout, install it to
its own prefix. Your application still needs to link the provider at build
time. The installer writes the executable for the smoke check.

```console
./scripts/ableton-link-provider.sh install "$HOME/.local/neume-link-gpl"
```

Use Ableton's test plan when accepting your application on a real setup.
It checks peer joining, tempo changes, transport, and network transitions.
[Ableton's Link test plan](https://github.com/Ableton/link/blob/master/TEST-PLAN.md)

## Exchange audio on localhost

The provider can publish and receive audio along the same beat timeline.
Run a publisher and subscriber on one host with the audio smoke.

```console
./scripts/ableton-link-provider.sh audio-smoke 20
```

The subscriber selects a channel by its persistent ID, then checks the
samples and the corresponding beats. A passing run prints `PASS link_audio`
with latency, jitter, dropouts, and queue overflow counts. The subscriber
also passes 48 kHz stereo through the asynchronous bridge at 44.1 kHz.
`PASS link_audio_bridge` gives the received frame count, rate correction,
and underrun and overrun counts.

If you rename a subscribed channel, the ID keeps the subscription attached.
If that ID disappears, the subscriber reports it disconnected until the same
ID comes back. Use `LinkAudioFormat::adaptation_config` to configure the
bridge for the incoming sample rate and block sizes.

For a stage setup, also test two physical hosts, sustained playback on
independent clocks, network recovery, and an independent Link Audio application.

## Test a structural edit followed by playback

Use a strict stereo profile for an idle output, with other Link applications
disconnected. Run this from the checkout.

```console
cargo run --locked --manifest-path providers/ableton-link/Cargo.toml \
  --example stopped_link_performance -- PROFILE.toml
```

The runtime starts stopped and adds a track while the peer stays subscribed
to the master channel. The peer then sees the new tempo, receives sounding
audio with mapped beat boundaries, and observes the transport stop.
[Audio profiles](../reference/audio-profiles.md)

## Keep the MIT boundary clean

When packaging the standard Neume binaries, check the license boundary and
build them from the root workspace. Build and package the optional provider
through `providers/ableton-link/Cargo.toml` with its own lockfile.

```console
./scripts/ableton-link-provider.sh boundary
cargo deny check licenses sources
```
