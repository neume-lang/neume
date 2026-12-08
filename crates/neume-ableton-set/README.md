# neume-ableton-set

`neume-ableton-set` gives an adapter a Rust value for a selection from an
Ableton Live Set. It can also describe an edit to that exact selection.

> **Status:** Neume is prerelease.

## Purpose

To rename a track, decode the selection as `SelectedSetScope`, then preview
a `SetPatch` against it. The fixture below records SDK support as
`SdkSupportVerification::UnknownUnverified`. Before applying a patch in
Live, test SDK compatibility and transactions on the installed build.

The `midi` clip variant represents ordinary MIDI Notes clips, including ones
with zero notes. Live 13 beta describes Step Sequencer clips separately and
restricts the ordinary note calls for them. An adapter can account for a
Step Sequencer clip as an unsupported capability in its scope or operation
report. [Live 13 beta release notes](https://www.ableton.com/en/release-notes/live-13-beta/)

## Highlights

- Stable selection, track, scene, clip, note, placement, lane, device,
  parameter, tuning, and asset source identities.
- Session cells, arrangement placements, clip loops, MIDI notes, and per-note
  MPE envelopes.
- Fixed-point tempo, parameter, automation, and MPE values with exact rational
  beat positions.
- Meter, periodic tuning, full MIDI tuning tables, and explicit automation
  segment shapes.
- Device and parameter references with ranges and units, plus bounded audio
  asset locators and optional content metadata.
- Target-scoped requirements and losses that remain serializable when they
  block application.
- An exact source Set revision and a deterministic canonical scope digest.
- Strict JSON with unknown-field rejection, bounded strings, a 16 MiB preparse
  document cap, and aggregate collection limits.
- Atomic patch validation with stale revision, scope digest, capability,
  requirement, and loss checks.

Validated collections use one canonical order. Reduced rational beat values
and fixed-point integers keep canonical JSON independent of floating-point
rendering and map iteration order. `SelectedSetScope::scope_digest` hashes the
validated canonical JSON with a domain marker.

## Use

Parse untrusted selected-scope input through the bounded entry point. Round
trips preserve every supported field.

```rust
use neume_ableton_set::{SdkSupportVerification, SelectedSetScope};

let bytes = include_bytes!("tests/fixtures/selected-scope-v1.json");
let before = SelectedSetScope::from_json(bytes)?;
let encoded = before.to_json()?;
let after = SelectedSetScope::from_json(&encoded)?;

assert_eq!(before, after);
assert!(matches!(
    after.sdk_support,
    SdkSupportVerification::UnknownUnverified { .. }
));
assert_eq!(after.scope_digest()?, after.scope_digest()?);

# Ok::<(), neume_ableton_set::SchemaError>(())
```

Patches are previewable values. An unsatisfied requirement or a loss with
`LossDisposition::Reject` still serializes and round trips so a UI can explain
why the proposal is blocked. Application rejects the blocker before any
candidate state is produced.

```rust
use std::str::FromStr;
use neume_ableton_set::{
    LiveName, PatchOperation, SelectedSetScope, SetPatch, SetRevisionDigest,
    Sha256Digest,
};

let bytes = include_bytes!("tests/fixtures/selected-scope-v1.json");
let scope = SelectedSetScope::from_json(bytes)?;
let mut track = scope.tracks[0].clone();
track.name = LiveName::new("Renamed lead")?;

let result_revision = SetRevisionDigest(Sha256Digest::from_str(
    "0000000000000000000000000000000000000000000000000000000000000002",
).expect("valid fixture digest"));
let patch = SetPatch {
    schema_version: 1,
    expected_revision: scope.set_revision,
    expected_scope_digest: scope.scope_digest()?,
    result_revision,
    operations: vec![PatchOperation::PutTrack { track }],
    requirements: Vec::new(),
    losses: Vec::new(),
};

let updated = patch.apply(&scope)?;
assert_eq!(scope.tracks[0].name.as_str(), "MPE Lead");
assert_eq!(updated.tracks[0].name.as_str(), "Renamed lead");

# Ok::<(), Box<dyn std::error::Error>>(())
```

Run crate verification from the workspace root:

```text
cargo test -p neume-ableton-set
cargo clippy -p neume-ableton-set --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Boundaries

The schema contains no SDK handles, UI formatting, JSON-RPC fields, socket or
file handoff assumptions, worker lifecycle, or background service state.
Source identities are opaque strings with a length limit. Audio locators describe referenced Set
assets and do not select a handoff transport.

Every scope contains exactly one gate for every `SetCapability` in canonical
order. `BoundaryCapabilityStatus::Represented` means the schema can encode a value.
Read `SdkSupportVerification` for the installed SDK's read and write support.

An unsupported boundary capability must have at least one matching
`SetRequirement` or `SetLoss`. Patch-specific accounting is separate from
scope-level accounting because one transformation can introduce constraints
that were not present in the source value.

`SetPatch` carries the exact source Set revision and selected-scope digest from
which it was prepared. `SetPatch::apply` checks both, verifies capability and
accounting preconditions, and validates a complete candidate while borrowing
the input. Its return value is the proposed state. A host adapter must
confirm the live revision and use the host's verified transaction and undo
mechanism before adopting that state.

## Documentation

See the [schema source](src/model.rs), [patch source](src/patch.rs), and
[complete repository fixture](tests/fixtures/selected-scope-v1.json). The
[Ableton Extensions integration guide](../../integrations/ableton-extensions/README.md)
describes the adapter boundary and its separate SDK acceptance.

The crate tests cover complete field round trips, exact capability coverage,
canonical digests, strict unknown-field rejection, malformed values, hard
aggregate limits, unsupported accounting, stale revisions, scope digest
mismatches, blocked-patch preview, operation conflicts, and atomic candidate
validation.

[MIT license](../../LICENSE)
