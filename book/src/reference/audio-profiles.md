# Audio profiles

An *audio profile* sets the device ID, sample rate, buffer, and channel map
for each physical stream. It can send the mix to one interface and capture
a microphone on another. A project snapshot stores performance settings. [Project file](project-format.md)

The schema version is currently `3`. Unknown fields, invalid identifiers,
duplicate roles, roles outside the requested channel count, and zero-valued
configuration fields are errors.

## Complete profile

```toml
{{#include ../../../examples/audio/studio.example.toml}}
```

Use `neume play --list-devices --json` or `:audio-profile list` in the TUI to
inspect backend names, persistent backend device IDs, supported directions,
sample formats, channel counts, rate ranges, and buffer ranges. A display name
is diagnostic text only. It is never accepted as persistent identity.

## Fields

| Field | Meaning |
| --- | --- |
| `schema_version` | Exact schema version. Only `3` is accepted. |
| `id` | Stable profile identity used in resolution provenance. |
| `output` | Required output stream request. |
| `input` | Optional input stream request. Omit it when capture is not part of this profile. |
| `clock` | Required for full duplex and forbidden for output only. Declares `shared_device` or `independent_bounded`. |
| `device.backend` | CPAL backend identity. |
| `device.backend_device_id` | Backend-reported persistent identity. Enumeration-scoped identities are rejected. |
| `sample_rate_hz` | Exact requested hardware rate. |
| `buffer_frames` | Exact requested fixed callback buffer. |
| `sample_format` | `f32`, `i16`, or `u16`. |
| `channels` | Exact requested interleaved channel count. |
| `roles` | Optional zero-based physical channel roles. Roles are tradition neutral tokens. |
| `roles.binding.bus` | Optional stable typed audio bus binding. Output accepts `track/NAME`, `group/NAME`, `send/NAME`, and `master`. Input accepts `input/NAME`. |
| `roles.binding.bus_channel` | `mono`, `left`, or `right`. |
| `roles.binding.polarity` | `normal` or `inverted`. The default is `normal`. |
| `fallback` | Complete, field-specific policy. Nothing falls back implicitly. |

## Resolution precedence

For every endpoint field, resolution uses this precedence:

1. source intent required by the live session;
2. an explicit invocation override;
3. the selected profile value.

Live stereo requires at least two output channels. A fallback may select
another supported count provided it still meets the source minimum and
accommodates the highest assigned role. An armed track or a CV route
requires an input stream.

The resolver is pure. It receives one enumerated device catalog and returns an
immutable open plan containing the resolved request, the negotiated endpoints,
field provenance, and every authorized fallback. Physical stream preparation
happens afterward.

## Fallback policy

| Field | Strict value | Optional fallback |
| --- | --- | --- |
| `device` | `reject` | `backend_default` |
| `sample_rate` | `reject` | `nearest_supported` |
| `buffer_size` | `reject` | `backend_default` |
| `sample_format` | `reject` | `first_supported` |
| `channels` | `reject` | `smallest_supporting_roles` |
| `input` | `reject` | `disable_input` when input is not required by source intent |

Every applied fallback is retained in `AudioNegotiationReport`. The CLI prints
each fallback at startup. The TUI shows the fallback count in its status bar
and the complete negotiated summary through `:audio-profile status`.

## Duplex clock policy

The output stream is Neume's transport clock. A profile with an input must say
whether input shares that physical clock or crosses from an independent
device. Matching nominal rates do not prove that two devices are synchronous.
Two independent 48 kHz crystal clocks can differ by tens or hundreds of parts
per million and eventually overflow or empty any fixed queue.

Use `shared_device` only when the input and output requests carry the same
backend-qualified device identity and the same rate:

```toml
[clock]
mode = "shared_device"
```

Use `independent_bounded` for separate physical devices.

```toml
{{#include ../../../examples/audio/split-clock.example.toml}}
```

The independent bridge is a bounded streaming sample-rate adapter. The input
callback writes complete logical frames into a fixed-capacity queue. Each
output callback renders exactly the frames required by the transport, using
linear interpolation and a proportional fill controller. The controller
adjusts its source step within `max_correction_ppm`; it never grows a queue,
blocks a callback, or hides a grossly incorrect device plan.

| Clock field | Meaning |
| --- | --- |
| `capacity_frames` | Fixed whole-frame queue capacity. Must be at least four. |
| `target_fill_frames` | Fill point maintained by adaptation. It must leave at least two frames on either side. |
| `max_correction_ppm` | Absolute source-rate correction limit. The default is 2,000 ppm. |
| `proportional_gain_ppm` | Correction produced by a fill error equal to the target depth. |

At 48 kHz the defaults give the queue about 42.7 ms of room on each side
of its 2,048-frame target. Choose a target deep enough for the hardware
and callback jitter. Measure round-trip latency separately. A sustained
bridge overrun, underrun, or correction pinned at the limit indicates a bad route, insufficient capacity, or device clocks outside
the declared operating envelope.

Recorded input always enters the loop recorder after independent-clock
adaptation. Takes therefore use output-domain frames and do not slowly change
length relative to the transport. Named physical input maps remain in force
before the bridge, so channel order and polarity are preserved.

## Runtime measurements

`RuntimeSnapshot` publishes the exact `DuplexClockMode`, cumulative input drift
relative to output transport, bridge fill and correction, overrun and underrun
counts, and separate callback and backend latency estimates for input and
output. `neume play` prints the clock mode at startup and includes live bridge
fill and correction under `--verbose`.

Callback size is measured from the buffers CPAL actually supplies. When the
backend timestamp is usable, Neume also publishes the device capture or
playback distance. If the backend supplies no usable timestamp, Neume uses the observed
callback buffer as a conservative one-way estimate.

Physical round-trip calibration is separate. It requires routing a real output
back to a real input, emitting a probe, and detecting that probe over several
trials. A hardware controller can publish the resulting median through
`LiveRuntime::publish_round_trip_calibration`. Runtime snapshots and active
performance logs then retain the minimum, median, maximum, and sample-rate
normalized result. Neume does not claim a physical round trip when no cable or
loopback route was measured.

Performance logs retain clock evidence when recording starts and stops, after
an exact reopen, and after a loopback calibration. This lets a later diagnosis
distinguish musical commands from the device timing conditions under which
they ran.

## Explicit physical channel maps

A role without a `binding` is an annotation. When every role in one stream is
unbound, output keeps the established default behavior: a stereo device
receives stereo, a mono device receives an equal-gain left/right fold-down,
and devices with more than two channels receive stereo on channels zero and
one with every later channel silent.

The presence of any binding activates an explicit map for that direction.
Only bound physical channels receive samples. Unbound and undeclared physical
channels are silent. This makes an unused stage output safe even when its
buffer contains data left by a driver or a prior callback.

Bindings are checked as typed `PortKind::Audio` sinks through the same
`TypedBus` algebra used by source routing. The live resolver then joins the
stable sink name to its existing owner:

| Binding | Existing owner and signal |
| --- | --- |
| `track/NAME` | Named MIDI or audio track after its fader and pan. |
| `group/NAME` | Named submix group after its group fader and pan. VCA groups have no audio buffer and are rejected. |
| `send/NAME` | Named send return after its effects, fader, and pan. |
| `master` | Final limited master, including the click when enabled. |
| `input/NAME` | Named physical input bus available to an `AudioCaptureRoute`. |

Each bus has exactly one of two valid layouts:

- one `mono` binding, which receives an equal-gain fold-down for output and
  produces one logical channel for input;
- one `left` and one `right` binding, which preserve stereo order even when
  the physical channel numbers appear in the opposite order.

Mixing mono and stereo coordinates, omitting one side, repeating one side, or
binding the same physical channel twice is an error before transport starts.
Polarity is applied at the physical boundary after the bus channel is chosen.
It therefore describes cabling or transducer polarity, not musical phase
processing inside a track.

For input, the profile owns physical roles and the session owns their musical
destination. An `AudioCaptureRoute` relates the name after `input/` to a named
audio track. The resolver produces one canonical logical block ordered by bus
name and then left/right side. It can also derive the minimal mono or stereo
map for one armed track, so the existing loop recorder does not capture
unrelated inputs.

The complete virtual eight-input/eight-output fixture exercises tracks,
groups, sends, master, named input buses, reversed physical stereo order,
polarity inversion, and an unmapped silent output:

```toml
{{#include ../../../examples/audio/virtual-8x8.example.toml}}
```

Repeated `--audio-role` and `--audio-input-role` invocation overrides replace
the complete role list with unbound annotations. This intentionally disables
the persisted explicit map for that direction. Put a stage channel map in the
profile when it must be reopened exactly.

## Loading boundaries

Applications have two authorized loading paths:

- `--audio-profile PATH` explicitly reads and parses a profile at the
  application edge.
- `--project-specification SPEC --project-lock LOCK` asks `neume-project` to
  verify the project, selected profile path, and exact locked bytes. The
  application then passes those opaque verified bytes to `neume-rt` for
  parsing.

`neume-live` receives an `AudioProfile` value. It does not read profile files,
verify project locks, or select project content. `neume-project` verifies
opaque bytes but does not parse the audio schema.

The existing `--project PATH` option is different. It loads a
`.neume-project` performance snapshot containing live mixer and session state.
It does not select or authorize a physical audio profile.

Offline rendering does not open physical streams and requires no audio
profile. `neume play FILE --output render.wav` therefore remains independent
of the host device catalog.

## Reopening

`:audio-profile reopen` reloads and parses the selected explicit profile at the
TUI application edge, revalidates the exact saved plan against one fresh
catalog, prepares all requested streams while paused, and starts them as one
transaction. It does not renegotiate a replacement or match a display name.
A profile change or hardware drift fails before transport is stopped.

Use `:audio-profile PATH` when you intentionally want a full runtime restart
with a different profile.

## Recovery after a stream fault

On a stream fault, the runtime coordinator stops transport, silences held
notes, and records the fault. The application control thread enumerates
devices, allocates resources, and builds replacement streams outside the
audio callback.

The CLI and TUI poll that coordinator. Their automatic policy is exact-only:

1. If the persistent device identity is absent, playback remains stopped and
   the status names each missing direction, backend, and persistent device ID,
   then reports the number of available replacements. A replacement is
   evidence only and is never selected automatically.
2. If the identity exists but any retained stream fact changed, playback
   remains stopped. Automatic recovery does not use profile fallbacks.
3. If the identity and complete configuration reappear exactly, the
   application reloads the same explicit profile and attempts one exact
   reopen transaction.
4. A successful transaction discards queued stale work, arms command and MIDI
   receipt cutoffs at the first replacement callback, restarts the exact stream
   plan, and reports the silent gap. A producer that received work before the
   cutoff cannot evade it by inserting later. The report records whether the
   transport tick and session revision remained unchanged. Other live state
   remains owned by the existing runtime; the recovery report does not claim
   to prove every part of that state.

An intentionally changed configuration requires the explicit same-shape
approval path owned by the runtime API or a full profile restart. Same-shape
means the new plan preserves the channel and clock topology required by the
prepared graph. Applications must present the proposed change before calling
that path. Neither control loop selects it automatically.

`AudioRecoveryReport` uses the following structured evidence fields:

| Field | Meaning |
| --- | --- |
| `incident` | Correlated fault identity, kind, detection time, prior transport state, and expected negotiation facts. |
| `recovered_at_ns` and `gap_ns` | Runtime-relative completion time and the saturating interval since fault detection. |
| `recovered` | Exact `AudioNegotiationReport` for the plan that became active. This is the configuration record. |
| `operator_approved_change` | Whether an incident-bound operator approval admitted changed facts. |
| `transport_resumed` | Whether transport was deliberately resumed after replacement. |
| `transport_and_session_revision_preserved` | Whether both the transport tick and session revision matched their values at the fault boundary. |
| `transport_tick_before` and `transport_tick_after` | Values used to establish transport continuity. |
| `session_revision_before` and `session_revision_after` | Values used to establish session revision continuity. |
| `stale_commands_discarded_before_report` | Gap-era commands observed and rejected through the acknowledged first replacement callback. A producer that reserved a receipt before the cutoff but inserts after report publication remains filtered later and is intentionally outside this immutable count. |
| `stale_input_events_discarded_before_report` | Gap-era input events observed and rejected through the acknowledged first replacement callback. A producer received before the cutoff but delayed beyond the report remains filtered later and is intentionally outside this immutable count. |
| `notes_silenced` | Whether every note-silencing path was armed. |

The runtime snapshot retains the complete report. The TUI status bar projects
the gap, exact or operator-approved configuration status, bounded transport
and session revision evidence, the stale command count, and the stale input
count observed before the report. In text mode, the CLI emits a single-line
`key=value` projection. In JSON diagnostic mode, it emits one structured JSON
object per line with the same runtime-owned facts. Repeated probe and failure
statuses are suppressed until the state changes.

Coordinator and formatting tests cover recovery decisions. Release
verification on physical devices still measures fault detection, device
reappearance, restart behavior, and the audible gap.

## Capture channels for CV

A score with a CV route requires an input stream wide enough for its
highest referenced physical channel. A route reads the one-based
channel in the host stream before named audio-bus mapping or polarity
changes. For `cv 5`, the negotiated input count must be at least five.
That channel is numbered `4` in the profile's zero-based role table.
A CV route can use the channel while the recorder is open.

The profile selects the capture device and clock relationship. The
score's `from` and `to` set the calibration. Check the exact negotiated
channel count with `:audio-profile status` and read the normalized
input with `:macros`. When changing interfaces, measure both endpoints
on the new channel, then update the route.
[Patch and calibrate CV](../how-to/route-cv-in.md)
