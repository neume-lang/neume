# Musical and runtime behavior baselines

The Rast fixture checks ascent, descent, and each phrase's relation to
the tonic. It also tests canonical formatting by comparing the schedule
with the one produced after unparsing and reparsing the source.
[Musical baseline tests](../../crates/neume-dsl/tests/architecture_baselines.rs)

## Musical fixtures

| Fixture | Relationship under test |
| --- | --- |
| Rast degree motion | The schedule retains the named frame and tuning. The phrases ascend and descend, the next period is an octave above, and the answer returns to the tonic. |
| Cyclic punctuation and interlocking parts | Punctuation coincides at the cycle boundary and stays within that cycle. Two distinct sets of onsets reconstruct the complete pulse grid. |
| Live solver | A one-bar source horizon becomes one concrete cycle. A cue retains its typed payload and the worker starts with that horizon. |

The cross-theory acceptance tests separately follow tonal, serial,
spectral, modal, cyclic, and external package values from source to
rendering and inspection. Realization tests cover candidate bounds,
exact path selection, committed identity across future edits, and
event and signal provenance. Where a structural change alters a
relationship, update the relevant assertion with the intended musical
semantics and check its consumers. [Cross-theory acceptance tests](../../crates/neume-cli/tests/cross_theory_acceptance.rs) ·
[Realization engine tests](../../crates/neume-realize/tests/engine.rs)

```console
cargo test --locked -p neume-dsl --test architecture_baselines
cargo test --locked -p neume-cli --test cross_theory_acceptance
cargo test --locked -p neume-realize --test engine
```

## Runtime budgets

A device callback must finish within its block size divided by its
sample rate. At 48 kHz, a 256-frame callback has about 5.333 ms. The
audio path uses preallocated buffers and bounded loops. Parsing,
candidate search, plug-in discovery, and instance activation run on
the control side. Read the negotiated capacities from the runtime and
test the reported overload behavior where a queue can fill.

The allocation tests exercise steady-state synth engine changes,
package lookups, and a sustained 4,096-block scheduling and synthesis
workload. These tests count allocations in their measured scope.
The timing suite measures separate release-mode workloads.
[Scheduling and real-time safety](../../book/src/explanation/scheduling-and-rt-safety.md) ·
[Allocation and capacity tests](../../crates/neume-cli/tests/performance_invariants.rs) ·
[Synth allocator test](../../crates/neume-synth/tests/rt04_no_alloc.rs)

## Reproducing performance checks

The timing tests warm each workload five times and collect 31
measurements. They check the 95th percentile for these fixtures.

| Workload | Limit |
| --- | ---: |
| Schedule 24 voices over 32 bars | 50 ms |
| Resolve 128 package entries | 2 ms |
| Realize a five-cycle ensemble | 50 ms |
| Prepare and admit a sparse revision to a 24-voice score | 50 ms |
| Edit a Tidal event token with stable topology | 2 ms |
| Process a 256-frame synth block at 48 kHz with 12 active voices | One block period |
| Render a quarter-second audio loop | 125 ms |

These thresholds apply to the named workloads. Actual devices,
plug-ins, and projects can have different timing. The performance
workflow runs the release-mode timing thresholds, deterministic
allocation checks, retained foreign-edit workload, and sustained
telemetry weekly and on manual dispatch.
[Timing tests](../../crates/neume-cli/tests/performance_regression.rs) ·
[Performance workflow](../../.github/workflows/performance.yml)

```console
cargo test --locked --release -p neume-cli --test performance_regression -- --ignored --nocapture
cargo test --locked --release -p neume-cli --test performance_invariants
cargo test --locked -p neume-synth --test rt04_no_alloc
```

## Listen to an offline render

Use a book score to hear a timing, tuning, instrument, or automation
change. The command below renders the Rast study with the built-in hosts.
Check for finite, audible samples without clipping. Preset and mix edits
can change peak level and RMS.
[Rast score](../../examples/book/maqam-rast/04-complete-study.neu) ·
[Built-in synths](../../book/src/reference/synth-presets.md)

```console
cargo run --locked -q -p neume-cli -- play \
  examples/book/maqam-rast/04-complete-study.neu \
  --output maqam-rast.wav --seconds 8
```
