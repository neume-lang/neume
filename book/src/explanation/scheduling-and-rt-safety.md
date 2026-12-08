# Scheduling and real-time safety

At 48 kHz, one stereo frame spans about 20.8 microseconds. A callback must
fill its block before the device needs it. Allocation, lock contention,
or a page fault can delay the callback and cause a click or dropout.

## In plain terms

Three rules govern neume's host-side audio path:

1. **Bounded host work per callback.** Queue sizes and scratch buffers are fixed before playback. No parsing, package resolution, Panproto checking, realization search, plugin loading, or file I/O runs on the audio thread.
2. **The control side never stalls the audio thread.** Mutable [`AudioWorld`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/runtime.rs) state is a single-owner token in a capacity-one channel. The device callback only tries to acquire it: if control code briefly owns the token, that block is silence rather than a wait.
3. **UI-polled state is read lock-free.** The read-mostly plugin state the UI polls every frame (parameters, GUI-open flags, MIDI mappings) is published through an [`arc_swap::ArcSwap`] `WorldSnapshot`, so those reads never contend for the world lock. Commands from the UI travel the other way through a non-blocking channel that the audio thread drains at the top of each block.

These rules apply to Neume's host-side code. Plugins execute their own
code inside the callback and can still miss the device deadline.

## The schedule

The schedule produced by [`crates/neume-dsl/src/schedule.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/schedule.rs) contains named `Pattern<MidiEvent>` values. Each pattern owns a start-tick-sorted event vector. Session materialization turns those patterns into MIDI clip slots before playback.

Score preparation also resolves record rows, checks module signatures, and
specializes functor applications. A voice receives the resulting scalar
settings and emits events before its clip is installed. If an edit leaves
a typed hole, preparation rejects that revision and the previous clip
can keep playing. [Typed definitions](../reference/typed-definitions.md)

Sparse live edits use the same division of labor. `LiveRuntime::apply_delta`
takes the `AudioWorld` ownership token on the control thread, clones the
affected session state, applies `ScheduleDelta::apply_to_session`, resolves the
cut, launch-grid, or crossfade ticks, and builds one or two
`PreparedScheduleSwap` values. It inserts them into a 64-step queue whose
capacity was reserved at runtime construction. If the entire edit does not
fit, none of its steps are inserted and the overflow counter increases.

At the boundary, the callback exchanges the prepared clip-slot vectors with
the live track vectors. It does not apply a delta, clone a pattern, construct a
crossfade, collect a due list, or sort the queue. The exchanged value now owns
the old pattern vectors and moves to the teardown worker; their destructors do
not run in the callback. A saturated teardown worker uses a pre-reserved
128-item overflow buffer. If both retirement destinations are full, a due swap
waits instead of allocating or destroying its payload on the audio thread.

## The audio callback

The cpal audio output thread calls the `block_fn` closure installed by `AudioSink::open` with a stereo buffer to fill. That closure non-blockingly takes the single-owner `AudioWorld` token and calls `audio_tick` in [`crates/neume-live/src/runtime.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/runtime.rs). If the token is temporarily on the control side, it fills the block with silence:

```rust,ignore
fn audio_tick(
    world: &mut AudioWorld,
    deps: &AudioDeps,
    out: &mut [f32],
    window: BlockWindow,
);
```

The driver advances the transport before the call, so `window.start_tick` / `window.end_tick` are the authoritative tick range for this block; `audio_tick` never re-derives the range. The headless `render_offline` path drives the same `audio_tick` in a tight loop.

Inside `audio_tick`, the flow is:

1. **Drain commands**: `cmd_rx.try_recv()` is polled non-blocking until empty, applying each UI command (fader moves, mutes, plugin-parameter sets) to `world` before rendering. Prepared schedule swaps are not commands; the control side has already placed them in the audio-owned boundary queue.
2. **Pump the schedule**: `Engine::pump_block_window_into(start, end, block_size, scratch)` ([`crates/neume-rt/src/engine.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-rt/src/engine.rs)) drains a bounded channel into the audio-owned fixed-capacity scheduler and writes due events into caller-owned scratch. Overload increments a drop counter instead of growing storage.
3. **Dispatch events**: each dispatched event is delivered to its bus's host. For built-in synth voices, the event becomes a note-on in the synth's per-channel queue. For plugins, the event becomes a `PluginEvent` in the plugin's `pre_block` queue. For external MIDI, the event becomes a MIDI byte in the midir output buffer.
4. **Render audio**: each bus's host renders into its per-bus buffer. For the built-in synth this is a per-voice DSP pass (oscillator, envelope, filter, voice mix). For plugins, this is `process(in_buf, out_buf, n_frames)`. For external MIDI, no audio is produced; the events flow to the port.
5. **Mix**: the mix-down sums the per-bus buffers with their respective `gain`, `pan`, mute / solo state into the master.
6. **Process sends**: each FX send (reverb, delay, compressor) reads its source buffer, processes it through the effect's `process_block`, returns its wet output to the master at the route's `amount` dB.
7. **Publish and output**: metrics are published back to the control thread through atomics, the read-mostly plugin snapshot is refreshed through the `ArcSwap` when a command changed it, and the final stereo buffer is written to `out`.

The synth's voice pool, the mix-down accumulator, effect state, scheduler
storage, dispatch scratch, schedule-swap queue, and teardown overflow storage
are allocated before playback. `Engine::pump_block_window_into` writes into
the callback-owned dispatch scratch; overload is counted rather than growing
that vector.

Not every older runtime branch has this shape yet. MIDI-input routing still
copies drained input and route vectors per block, telemetry refresh can lock
its meter buffer, and plugin implementations control what their own `process`
methods do. The regression gate therefore makes a narrower, testable claim:
the generalized architecture's parsing, package/schema, transform,
realization, and schedule-materialization work cannot enter `audio_tick`, and
the prepared-swap boundary itself neither materializes nor collects.

## How parameter changes reach the audio thread

The DSL's `param HOST.PARAM = EXPR` mappings (set up at parse time) become entries in a `ParamRuntime` ([`crates/neume-live/src/param_runtime.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/param_runtime.rs)). The ParamRuntime owns each parameter's evaluator (a constant, an LFO, an envelope, a CC-mapped value, a tempo-locked ramp). On each audio block:

- The audio thread asks the ParamRuntime for the current parameter values.
- The ParamRuntime evaluates the LFOs / envelopes / ramps against the transport tick.
- The values are written into the corresponding host's parameter slots.

The ParamRuntime is itself lock-free; its internal state is per-parameter, per-evaluator, and updates happen in the audio thread (the evaluators are pure functions of the tick).

Runtime parameter changes from the UI (e.g. user moving a fader) flow through the command channel:

- UI thread sends a `Command::SetVolume(track, db)` through a `crossbeam-channel::Sender`.
- Audio thread (or a runtime pump on a dedicated thread) calls `runtime.try_recv()` non-blocking on each iteration.
- When a command arrives, the runtime updates the relevant atomic / arc-swapped slot.

The pattern: any *state* the audio thread reads is in an atomic or `arc-swap` pointer; any *event* the UI sends is a small struct in a bounded SPSC or MPSC channel.

## Plugin hosting

CLAP and VST3 plugins are subject to the same constraints. A well-behaved plugin's `process()` callback is allocation-free; a misbehaving plugin will glitch the audio. The hosting wrappers in `clack-host` and the `vst3` crate wrap the plugin's `process()` to enforce buffer alignment and to translate event types, but they cannot make a malloc-on-process plugin real-time-safe.

The `crates/neume-rt/src/plugin_host.rs` traits expose a `process(events, in_buf, out_buf, n_frames)` interface that mirrors CLAP / VST3 conventions; the engine pumps each plugin's queue and audio block in the audio thread.

## Sample-rate and PPQ

The runtime defaults are 48 kHz sample rate and 480 ticks per quarter note. The conversion between ticks and audio samples uses fixed-point arithmetic to avoid floating-point drift over long sessions. The helper functions:

```rust,ignore
fn frames_to_ticks(frames: u32, sample_rate: u32, bpm: f64, ppq: u32) -> Ticks;
fn ticks_to_frames(ticks: Ticks, sample_rate: u32, bpm: f64, ppq: u32) -> u64;
```

live in [`crates/neume-engine/src/scheduler.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-engine/src/scheduler.rs). The `ticks_per_second` depends on tempo: at 120 BPM with 480 PPQ, $\mathrm{ticks/sec} = 120 \cdot 480 / 60 = 960$.

## Drift, jitter, latency

The system targets sub-millisecond jitter. The dominant latencies are:

- **Audio buffer size**: 256 frames at 48 kHz is 5.3 ms; 128 frames is 2.7 ms. This is the round-trip MIDI-to-audio latency for events scheduled inside the buffer.
- **MIDI clock PLL**: when slaving to external MIDI clock, the PLL ([`crates/neume-rt/src/midi_clock.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-rt/src/midi_clock.rs)) has a tunable bandwidth (default 0.1) that trades responsiveness against jitter.
- **Plugin latency**: each plugin reports a per-process latency in samples; the engine compensates by pre-rolling.

## Verification

The audio boundary is verified by:

1. **Property tests** in [`crates/neume-live/tests/`](https://github.com/neume-lang/neume/tree/main/crates/neume-live/tests) that compare offline renders against expected event traces.
2. **Golden WAVs** in [`crates/neume-live/tests/golden_wav.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/tests/golden_wav.rs) that bit-compare the render of a fixed `.neu` file against a checked-in reference.
3. **Manual latency / jitter measurement** through the `meter --realtime` mode, which streams sub-100 ms meter reports to stderr; consistent timings indicate a stable audio thread.
4. **Source-boundary regression tests** reject callback-side delta application, crossfade construction, due-list collection, and generalized parsing, Panproto, realization, or performance-log dependencies.
5. **Capacity tests** fill the prepared-swap queue, prove a two-step crossfade is rejected atomically, and assert that both the pending queue and deferred-teardown buffer retain their reserved allocations.
6. **Sustained workload tests** drive 4,096 mixed scheduler and synth blocks after warm-up and require zero allocations, stable scratch capacity, and no drops while the workload remains inside fixed bounds.
7. **Telemetry tests** publish 4,096 callback measurements with injected recoverable underruns and require monotonic dropout counts, finite bounded CPU load, and no false fatal-stream state.

### Recorded deterministic budgets

Ordinary workspace tests use operation and capacity budgets. A separate
release-mode performance workflow samples six stable wall-clock classes and
checks explicit 95th-percentile thresholds. This separation keeps machine load
from obscuring allocation, capacity, and overload regressions.

| Boundary or fixture | Fixed size | Enforced behavior |
|---|---:|---|
| Runtime command ingress | 256 commands | Non-blocking callback drain; control-side must-deliver commands have a 250 ms deadline |
| Scheduler feed | 16,384 events | Excess submissions increment `dropped_schedule_events` |
| Callback dispatch scratch | 32,768 events | Full feed plus full deferred scheduler fits without growth |
| Prepared schedule swaps | 64 steps | A cut/boundary uses one step; a crossfade uses two; an edit that does not wholly fit is rejected and counted |
| Teardown handoff | 64 items | Callback uses `try_send`; it never waits for teardown |
| Teardown overflow | 128 items | Capacity is retained across flushes; a due swap waits if retirement is saturated |
| Package-resolution fixture | 128 packages | Every exact lookup succeeds; an absent ID does not trigger discovery |
| Exact-realization fixture | 2 positions × 2 candidates | Exactly 4 candidates and 4 transitions are evaluated, matching the brute-force oracle |
| Live-realization fixture | 3 requests, horizon 2, 1 edit, 2 slides | Exactly 4 worker searches; 128 audio observations cause no search evaluation |

These are regression budgets, not advertised maximum project sizes. Raising
one requires an explicit code-and-documentation change plus an explanation of
the memory and deadline tradeoff.

### Release-mode performance gate

The performance gate uses five warm-ups followed by 31 measurements per class.
It checks a 24-voice schedule below 50 ms, 128 exact package lookups below 2 ms,
a five-cycle realization below 50 ms, and a local incremental Tidal edit below
2 ms at the 95th percentile. A 256-frame callback with 12 active synth voices
must fit its 5.333 ms physical period at 48 kHz. A quarter-second offline audio
render must complete in 125 ms, which is at least twice real-time throughput.

Run it explicitly:

```sh
cargo test --release -p neume-cli \
  --test performance_regression -- --ignored --nocapture
```

These thresholds detect coarse regressions on shared runners. They are not a
substitute for device-level latency and dropout measurement.

## Browser render batches

A portable render batch carries prepared events for absolute sample frames.
The decoder validates target handles, coverage, order, and a checksum.
After admission it can select the events for a block from the existing
packet. A native and WebAssembly fixture verifies audible onset timing
for each built-in synth path. [Render batch wire format](https://github.com/neume-lang/neume/blob/main/docs/architecture/browser-render-abi.md)

## See also

- [Reference: TUI](../reference/tui.md) for the inspectors that monitor the runtime.
- Implementation: [`crates/neume-rt/`](https://github.com/neume-lang/neume/tree/main/crates/neume-rt), [`crates/neume-live/`](https://github.com/neume-lang/neume/tree/main/crates/neume-live).
- [Explanation: architecture](./architecture.md) for the full stage-by-stage dataflow.
