# Project file (`.neume-project`)

Save a `.neume-project` when you want to bring back a performance's
mixer and other runtime settings. The
[`*.neume-spec.toml` project specification](./project-specification.md)
declares the inputs, and the `*.neume-lock.json` project lock records
the exact inputs Neume verified.

A `.neume-project` is a JSON snapshot of the runtime state for a `.neu`
source file: per-track mixer settings, send slots, insert effects,
plugin-parameter overrides, optional bounded native plugin state, persisted
audio-take references, group
(VCA / submix) mixer state, click-track state, per-channel synth-preset
assignments, and transport BPM plus launch quantization. The format is
defined in
[`crates/neume-live/src/project.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/project.rs).

Save multiple snapshots of the same `.neu` file to recall different
performance settings.

## What a project does and does not capture

A snapshot stores settings you can change during a performance.

- per-track mixer state: volume (dB), pan, mute, solo, record-arm,
- per-track send slots (destination track name, amount, pre / post tap, enabled),
- per-track insert-effect chains,
- per-track plugin-parameter overrides, recorded by `param_id` and `param_name` so the loader can re-resolve a parameter even if the plugin renumbers its parameters between loads,
- per-track opaque CLAP or VST3 state when the exact host advertises native
  state support,
- metadata and WAV paths for recorded takes that have been persisted to disk,
- group (VCA / submix) mixer state, captured by group name,
- click-track state and per-channel built-in-synth preset assignments,
- transport BPM and launch quantization, and the transport time signature.

It does **not** capture the transport position (playhead / current bar), plugin
binaries, a portable or inferred preset name, or raw audio samples inside the
JSON document. A persisted take remains a separate WAV asset; the project
stores its path and playback metadata. Loading restores identity-matched
native plugin bytes, mixer, send, insert-effect, plugin-parameter, take, group,
click, synth-preset, BPM, and meter state; it never seeks the playhead.

It also does not declare module roots, WebAssembly component and manifest
pairs, device or audio profile roots, project assets, external adapter
configuration, native package requirements, or lock digests. Those fields
belong to the project specification and lock.

To move this snapshot together with its exact source, specification, lock,
assets, takes, profiles, adapters, and distributable extensions, use a
[checked project bundle](./project-bundles.md). The bundle retains this JSON
byte-for-byte and does not absorb its schema.

## Writing a project

```text
neume project save FILE.neu --output PROJECT.json
```

Builds a fresh session and its plugin hosts from `FILE.neu` without opening an
audio device, captures the default state plus any cooperative native plugin
state, and writes it to `PROJECT.json`. `--output` also accepts `-o`; when
omitted the file is written to `<source>.neume-project` next to the source.
Unsupported or failed native capture is visible and does not discard
parameter snapshots.

## Reading a project

```text
neume project load PROJECT.json --audio-profile PROFILE.toml
```

Locates `PROJECT.json`'s referenced `.neu` source, activates candidate plugin
hosts as part of runtime startup, validates and restores exact-identity native
state, and applies the project's parameter and other overrides through
[`Project::apply_with_source`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/project.rs).
The convenience [`Project::apply`] wraps `apply_with_source` using the
project's own recorded SHA.

## Schema

```rust,ignore
pub struct Project {
    pub created_at: String,          // RFC 3339 UTC timestamp
    pub updated_at: String,          // RFC 3339 UTC timestamp
    pub source_file: String,
    pub source_sha256: String,
    pub transport: TransportState,
    pub tracks: Vec<TrackState>,
    pub groups: Vec<GroupState>,
    pub click: Option<ClickState>,
    pub synth_programs: Vec<(u8, String)>,   // (midi_channel, preset_name)
    pub meter: Option<(u32, u32)>,           // (beats_per_bar, beat_unit)
}
```

The snapshot schema has no version field. `Project::load` requires the
fields shown above and rejects unknown fields throughout the document.
A schema change during prerelease can require a fresh snapshot.

### `source_file` and `source_sha256`

`source_file` is the `.neu` path the project is bound to (relative to the project file when possible, absolute otherwise). On load the CLI resolves it beside the project file, or uses it directly when absolute. `source_sha256` is the SHA-256 hex digest of the source bytes at capture time; a mismatch on load prints a warning to stderr, is recorded as an `ApplyDiagnostic::SourceMismatch`, and the apply still runs (mixer state by track name still applies, but plugin-parameter cross-checks are skipped).

### `TransportState`

```rust,ignore
pub struct TransportState {
    pub bpm: Option<f64>,             // None keeps the source's @bpm
    pub launch_quantize: LaunchQuantize,
}
```

No transport position is captured; only the live BPM (or `None` to keep the source's `@bpm`) and the launch-quantization grid.

### `TrackState`

```rust,ignore
pub struct TrackState {
    pub name: String,
    pub volume_db: f32,
    pub pan: f32,                     // -1.0 to 1.0
    pub mute: bool,
    pub solo: bool,
    pub arm: bool,
    pub sends: Vec<SendState>,
    pub plugin_param_overrides: Vec<PluginParamOverride>,
    pub plugin_state: Option<ProjectPluginState>,
    pub effects: Vec<EffectSlot>,
    pub takes: Vec<AudioTakeState>,
}
```

Tracks re-bind by `name` on apply, including after source track reordering.
Insert effects retain their declared slot order. Each `AudioTakeState`
identifies a clip slot and an external WAV asset; `Project::inject_takes`
reconstructs those clips before playback.

### `ProjectPluginState`

```rust,ignore
pub struct ProjectPluginState {
    pub schema_version: u32,
    pub format: ProjectPluginStateFormat, // Clap | Vst3
    pub native_id: String,
    pub authored_identity_sha256: String,
    pub payload_sha256: String,
    pub payload_hex: String,
}
```

`plugin_state` is `None` when a track has no external plugin or the plugin does
not advertise its native state extension. CLAP payloads are the exact bytes
owned by `clap.state`. VST3 payloads use a small Neume-owned frame containing
the component bytes followed by optional controller bytes. On restore the host
calls `IComponent::setState`, then
`IEditController::setComponentState(component_state)`, then
`IEditController::setState(controller_state)` when controller bytes exist.

Neume treats every native payload as opaque. Before bytes reach a plugin it
checks:

- project state schema version;
- the 16 MiB decoded payload limit;
- lowercase even-length hexadecimal encoding;
- the payload SHA-256 digest;
- the exact authored plugin fingerprint digest;
- the native CLAP plugin ID or normalized VST3 class ID; and
- the 64 MiB complete project-file limit before JSON deserialization.

A changed, missing, incompatible, or non-cooperative plugin produces a
`PluginStateDiagnostic`. It does not receive the bytes. Parameter overrides
remain a separate recovery path and are applied after native state because a
native restore may reset parameter values.

### `SendState`

```rust,ignore
pub struct SendState {
    pub target: String,              // destination track name
    pub amount_db: f32,
    pub mode: SendMode,              // Pre | Post
    pub enabled: bool,
}
```

Sends store their destination's name so they can find the track after
reordering.

### `PluginParamOverride`

```rust
pub struct PluginParamOverride {
    pub param_id: u32,               // plugin-stable id at save time
    pub param_name: String,          // used for resolution on load
    pub value: f32,                  // plain (non-normalized) value
}
```

Captures both the plugin-stable `param_id` and the human `param_name`. Load resolves by `param_name` against the live host, falling back to the recorded `param_id` only when the source SHA matches, so a plugin that renumbers its parameters between versions still picks the right knob.

### `GroupState`

```rust
pub struct GroupState {
    pub name: String,                // re-binds on apply
    pub volume_db: f32,
    pub pan: f32,                     // -1.0 to 1.0
    pub mute: bool,
    pub solo: bool,
}
```

One VCA / submix group's live-mutable mixer state, captured by name. Group membership and the VCA / submix distinction live in the `.neu` source and are not captured here.

### `ClickState`

```rust
pub struct ClickState {
    pub enabled: bool,
    pub volume_db: f32,
    pub regular_hz: f32,             // regular-beat sine frequency
    pub accent_hz: f32,              // accent-beat sine frequency
    pub accent_beat: u32,            // 1-based accented beat in the bar
}
```

The click synth lives on the audio thread outside the session, so this is read back at capture time and re-applied with the `SetClick*` commands. `click` is `None` on files that did not capture it, and apply then leaves the live metronome untouched.

## Diffing two projects

```text
neume project diff BEFORE.json AFTER.json
```

Prints a human-readable diff: which transport, meter, click, synth-program, group, and per-track fields changed. The implementation is at [`crates/neume-cli/src/diff_project.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-cli/src/diff_project.rs).

Use case: at the end of a live set you save a project; at the start of the next set you save another; the diff shows what changed during the performance.

## Apply diagnostics

`Project::apply_with_source` returns a list of `ApplyDiagnostic` values reporting non-fatal issues:

```rust
pub enum ApplyDiagnostic {
    SourceMismatch { expected: String, actual: String },
    UnknownTrack { track: String },
    UnknownSendTarget { track: String, target: String },
    UnknownPluginParam { track: String, param_name: String },
    UnknownGroup { name: String },
    CommandDropped { command: String },
    StreamDead,
}
```

`apply` never aborts on a partial-restore failure; it records the mismatch and continues so the operator always gets the safe parts (mixer state, transport) even when a plugin-specific override cannot be re-bound. Restore commands are must-deliver: a saturated command channel surfaces `CommandDropped` for the affected knob, and a dead audio output stream surfaces `StreamDead` and aborts before enqueueing commands nothing would drain. Each diagnostic has a `summary()` string suitable for stderr or a status bar; the CLI prints them as warnings on stderr and the load proceeds.

Opaque state has its own `PluginStateDiagnostic` because it is restored into
an exclusively owned host before or immediately after runtime publication,
not through the parameter command vocabulary. The variants distinguish
unsupported state, capture failure, missing plugin, authored identity
mismatch, and native restore failure.

Schema mismatches are not apply diagnostics: strict JSON deserialization fails
before a project reaches `apply`.

## SHA verification workflow

Compare mixer settings by saving a snapshot at each point in the performance.

1. Save the `.neu` file.
2. `neume project save FILE.neu --output set1.json`.
3. Perform / iterate on the `.neu` file.
4. `neume project save FILE.neu --output set2.json`.
5. `neume project diff set1.json set2.json` to see what changed.
6. Commit both projects and the `.neu` file together in version control.

When loading a project against a modified `.neu` source, the SHA mismatch warning prompts you to either update the project (re-save) or roll back the source.

## See also

- [Reference: project specification and lock](./project-specification.md) for
  the declarative environment and exact local resolution evidence.
- [Reference: CLI](./cli.md) for the `project save`, `project load`, and
  `project diff` subcommands.
- [How-to: save and load a runtime project](../how-to/save-load-project.md).
- Implementation: [`crates/neume-live/src/project.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/project.rs).
