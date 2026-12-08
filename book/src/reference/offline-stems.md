# Offline stem rendering

Neume captures aligned stereo stems from the mixer's buffers during a
single offline master render. All stems share the render's schedule and
transport.

## Render canonical master contributions from the CLI

Pass `--stems DIRECTORY` with `neume play --output`:

```sh
cargo run -p neume-cli -- play examples/golden/synth_groups.neu \
  --output renders/master.wav \
  --stems renders/stems
```

The command writes:

```text
renders/
  master.wav
  stems/
    stem-000-...
    stem-001-...
    stems.neume-stems.json
```

The CLI chooses a non-overlapping contribution set at the master input:

- A direct MIDI or audio track is captured after its effects, fader, VCA gain,
  and pan.
- A submix group is captured after its group fader and pan.
- A send return is captured after its effects, fader, and pan.
- A track owned by a submix is omitted from this set because the group stem
  already contains it.
- A VCA group is not an audio bus, so it cannot produce a group stem.

Every WAV has the same sample rate, channel count, start frame, and frame
count. The master remains the normal post-limiter output. If the click is
enabled, it is included in the master after the limiter.

## Select exact stages from Rust

Applications can request diagnostic taps or contribution taps with the
`neume_live::StemSelection` API:

```rust,ignore
use neume_live::{
    LivePlugins, RuntimeOptions, StemRequest, StemSelection, StemSource,
    StemStage,
};

# fn render(session: neume_live::Session) -> Result<(), neume_live::RuntimeError> {
let selection = StemSelection::new([
    StemRequest::new(
        StemSource::Track { name: "lead".into() },
        StemStage::TrackPostEffectsPreFader,
    ),
    StemRequest::new(
        StemSource::Track { name: "lead".into() },
        StemStage::TrackPostEffectsPostFader,
    ),
    StemRequest::new(
        StemSource::Master,
        StemStage::MasterPreEffects,
    ),
]);

let track_count = session.tracks.len();
let rendered = neume_live::runtime::render_offline_with_stems(
    session,
    LivePlugins::empty_for(track_count),
    &RuntimeOptions::default(),
    48_000,
    512,
    48_000,
    &selection,
)?;

assert_eq!(rendered.master.len(), 96_000);
assert!(rendered.stems.iter().all(|stem| stem.samples.len() == 96_000));
# Ok(())
# }
```

The public API sequence above is compiled and executed by
`crates/neume-live/tests/offline_stems.rs`; the book marks the block ignored
only because standalone `mdbook test` does not link workspace crates.

`StemSelection::new` sorts requests and removes duplicates. Request order and
duplicate requests therefore cannot change filenames, manifest order, or
audio output. Validation occurs before rendering starts. Unknown names,
source and stage mismatches, invalid group topology, and attempts to capture
a VCA group return `StemError`.

## Stage reference

| Source | Stage | Exact signal |
| --- | --- | --- |
| Track | `TrackPostEffectsPreFader` | Insert effects have run. Track fader, VCA gain, and pan have not run. |
| Track | `TrackPostEffectsPostFader` | Insert effects, track fader, VCA gain, and pan have run. This is the routed track contribution. |
| Group | `GroupPreFader` | Member contributions have been summed. Group fader and pan have not run. |
| Group | `GroupPostFader` | The group fader and pan have run. This is the group contribution to the master. |
| Send | `SendPreEffectsPreFader` | Send taps have been accumulated. Return effects, fader, and pan have not run. |
| Send | `SendPostEffectsPreFader` | Return effects have run. Return fader and pan have not run. |
| Send | `SendPostEffectsPostFader` | Return effects, fader, and pan have run. This is the return contribution to the master. |
| Master | `MasterPreEffects` | Direct tracks, submix groups, and returns have been summed. |
| Master | `MasterPostEffectsPreLimiter` | Master effects, fader, and pan have run. The limiter has not run. |
| Master | `MasterPostLimiter` | The limiter has run. The click overlay has not been added. |
| Master | `MasterFinalOutput` | Final offline output, including the click overlay when enabled. |

Muted and solo-suppressed sources are represented exactly as they behave in
the mixer. A post-fader contribution from a silenced source is zero. A
pre-fader diagnostic tap is taken at the named point, subject to the mixer's
existing solo and send rules.

## Recombine at a declared boundary

The manifest labels only routed post-fader taps as contributions. It records
their destination and mixer order. Diagnostic taps are marked
`DiagnosticOnly` because they may overlap other taps.

The canonical contribution set can reconstruct `MasterPreEffects` by adding
samples in the recorded order. The manifest also records a floating point
absolute tolerance for verification.

Sum the contributions, then run the master effects and limiter once.
Those processors can be nonlinear, so processing the stems individually
can yield a different mix. The final
output can also contain a click overlay that is not present at the master
input boundary.

## Read the manifest

`stems.neume-stems.json` records:

- Schema version, sample rate, channel count, total frames, and block size.
- The common frame and transport tick origin.
- Transport advance, rendered block, and mixer traversal counts.
- Each stem's stable ID, source, stage, relative WAV path, and frame range.
- Each stem's diagnostic or contribution role.
- The additive target, tolerance, and nonlinear processing limits.

Keep the stem manifest with the WAV files. For session and plugin settings,
save a [project snapshot](project-format.md).

## Single traversal guarantee

For each block, the offline path advances one transport, calls the normal
audio tick once, and enters the existing mixer traversal once. Selecting more
stems copies more already computed buffers, but it does not change scheduling,
plugin activation, effects, sends, limiter behavior, or master audio.

The manifest counters make this contract observable. For a completed render,
`transport_advances`, `rendered_blocks`, and `mixer_traversals` are equal,
independent of the number of requested stems.
