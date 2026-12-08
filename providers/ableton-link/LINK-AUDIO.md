# Link Audio channels and timing

Publish audio to a Link peer or subscribe to one of its channels. The
provider uses the same `AblLink` object for audio, tempo, phase, and
transport. Select a channel by its ID to keep it across a rename or
reconnect.

## Availability

`native_link_audio_availability()` and
`RustyLinkProvider::link_audio_availability()` report availability in the
separately built provider. The local checks below exercise that provider and
its resampling path. Verify exchange with the peer application and network
you intend to use.

## Link Audio protocol

Publish through a sink and subscribe by source ID. Transmitted samples are
signed, interleaved 16-bit integers. Source callbacks run on Link threads,
and the callback's pointers expire when it returns.

Save the sender's session state, quantum and begin beat when you render a
buffer. Commit the samples using that same state. For incoming audio, map
both beats through a captured local session state and handle failure when the
packet names a foreign session. The incoming size and rate come from the
sender and network. [Ableton Link documentation](https://ableton.github.io/link/) · [C API](https://github.com/Ableton/link/blob/master/extensions/abl_link/include/abl_link.h)

The provider and its local fork remain GPL-2.0-or-later under Ableton's
official [Link license](https://github.com/Ableton/link/blob/master/LICENSE.md).

## Native design

`src/link_audio.rs` provides exact eight-byte `LinkAudioPeerId`,
`LinkAudioChannelId`, and `LinkAudioSessionId` values. Mutable names are
presentation metadata and never replace identity.

`NativeLinkAudioPublisher` owns one native sink. It obtains the persistent
channel ID directly, retains a preallocated sample buffer, captures one
session state at the start of a render, and commits that exact state with the
rendered buffer. A rename changes only the channel name.

`NativeLinkAudioSubscriber` selects one exact source ID. Its Link-managed
callback copies samples and metadata into a fixed pool and bounded queue. It
does not invoke user code, block, or allocate packet storage. The consumer
maps both foreign begin and end beats through a captured local session state.
Sequence gaps, out-of-order packets, disconnects, reconnects, oversize input,
and queue overflow update distinct telemetry fields.

`LinkAudioFormat::adaptation_config` returns Neume's existing
`AsyncBridgeConfig` for incoming format changes. The stream uses
Neume's shared resampler and clock adaptation.

`SimulatedLinkAudioProvider` remains useful for deterministic lifecycle,
identity, queue, and telemetry tests. Its results are simulator evidence only.

## Local verification

Run all repository-safe checks from the Neume root:

```console
cargo fmt --manifest-path providers/ableton-link/Cargo.toml --all -- --check
cargo test --locked --manifest-path providers/ableton-link/Cargo.toml
cargo clippy --locked --manifest-path providers/ableton-link/Cargo.toml \
  --all-targets -- -D warnings
./scripts/ableton-link-provider.sh boundary
./scripts/ableton-link-provider.sh audio-smoke 20
```

The localhost smoke creates two independent peers, publishes sixteen exact
125-frame signed stereo buffers, discovers the persistent channel ID, selects
that exact ID, and checks sample order, dimensions, sequence, and local beat
mapping. Received 48 kHz audio feeds the bounded asynchronous bridge with a
44.1 kHz render target. It verifies the result across 64-, 96-, and 80-frame
blocks. The smoke confirms native packet delivery before it starts measuring
latency or taking stream continuity counters. A verified run reported the
following figures.

```text
PASS link_audio buffers=16 channel=7e764d2d7a2d6626 peer=75797a7d5f354c61 latency_min_us=1236 latency_max_us=2300 jitter_us=1064 dropouts=0 overflows=0 startup_packets=1
PASS link_audio_bridge input_hz=48000 output_hz=44100 input_frames=2000 output_frames=1504 blocks=19 fill_frames=429 correction_ppm=2000 underruns=0 overruns=0
```

The unit corpus also covers queue overflow and reuse, persistent identity
across renames, lifecycle, explicit selection, one-use render timestamps,
begin and end mapping, dropouts, out-of-order buffers, exact-ID reconnect,
rejected target changes, telemetry, existing clock-domain adapter reuse, and
the GPL versus MIT metadata boundary.

The [stopped-edit performance example](./README.md#play-a-stopped-structural-edit-over-link)
uses the production Neume runtime, its callback-committed reload receipt,
and the same Link channel before and after the edit. The second local peer
checks shared tempo, mapped sounding packets, and the final stop. The
example runs on an explicit stereo audio profile.

Three consecutive Apple Silicon runs using a 48 kHz BlackHole output each
committed revision 1 while stopped and then reached 137 BPM. The three
runs received 9, 8, and 10 sounding packets before observing the shared
stop. The runtime and subscriber used the same channel throughout each run.

## Check two independent hosts

Choose a Link Audio channel on the second host. Rename it, disconnect, and
reconnect. Watch for the same peer and channel IDs and confirm that link
tempo, phase, and start and stop still follow the shared session.

Use independent audio clocks and change the sender's block size or rate.
The asynchronous bridge reports queue fill, correction, underruns and
overruns. Interrupt the network and check reconnect behavior and dropout
counters. If you use Ableton Live, run the exchange with Live itself. Repeat
the relevant checks for each supported operating system and network.
[Ableton's Link test plan](https://github.com/Ableton/link/blob/master/TEST-PLAN.md)
