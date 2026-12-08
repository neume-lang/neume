# Device profiles

A *device profile* records external hardware's USB identity, MIDI port
roles, channel layout, CC numbers, and capabilities. The runtime loads
TOML profiles and composes them by default-mediated record merge.

The schema is defined in [`crates/neume-devices/src/profile.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-devices/src/profile.rs).

## TOML schema

```toml
description = "Elektron Digitakt II drum machine"
refines = ["elektron/_base"]

[identity]
vendor_name = "Elektron"
model_name = "Digitakt II"
vendor_id = 5689
product_ids = [16, 17]
udi_family = 26
udi_family_member = 3

[ports]
[[ports.role]]
kind = "midi"
name_glob = "Digitakt II MIDI"
direction = "duplex"

[channel_layout]
auto_channel_default = 15
per_track = [
  { track = 1, channel = 0 },
  { track = 2, channel = 1 },
  # ...
]

[[capabilities]]
firmware_min = [0, 0, 0, 0]
cc = [
  { param = "filter_freq", cc = 70, value_range = [0, 127] },
  { param = "filter_resonance", cc = 71, value_range = [0, 127] },
]
```

Registry names come from paths relative to the profile directory, so
`devices/elektron/digitakt_ii.toml` is registered as
`elektron/digitakt_ii`. Stored channels are zero-based; DSL `channel`
overrides remain the familiar one-based MIDI values.

## Loading profiles

`neume play` loads profiles from a `devices/` directory next to the
source file. The TUI uses `devices/` relative to its working directory
when it starts a runtime. In Rust, give the whole directory to the
registry loader.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:load_device_directory}}
```

Or one at a time:

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:load_one_device}}
```

## DSL surface

A `device` declaration binds a profile to a name:

```neume
device dt = elektron.digitakt_ii { channel=1 }
device dt2 = elektron.digitakt_ii { channel=2 }
```

The `{ KEY=VAL, ... }` block overrides specific profile fields for this instance. A bus then targets the device:

```neume
bus dt_out : device 'dt'
```

At runtime startup the named profile composes its `refines` chain, selects a compatible output or duplex port role, and applies the declaration's `channel` override or the profile's default channel layout. The resulting route uses the existing external-MIDI sink. A device used as a `route` source similarly selects an input or duplex role.

## Audio interfaces with CV inputs

Use an audio profile for a DC-coupled input. It chooses the host device
and stream width. The `route audio` block in the score selects a
one-based physical channel and calibrates its gesture between two
readings. For a CV-to-MIDI converter, use a device or MIDI input
declaration and bind its CC to the same gesture.
[Choose a reply with CV or MIDI](../how-to/route-cv-in.md)

## Profile composition

Two profiles compose via default-mediated merge:

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:compose_device_profiles}}
```

The merge copies the base profile's bindings, then replaces conflicting
fields with the override's values. Use it to record firmware-specific
changes to a stock profile.

## UDI (Universal Device Inquiry)

Devices that respond to the MIDI Universal Device Inquiry sysex (`F0 7E 7F 06 01 F7`) report their identity in the reply. The functions

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:universal_device_inquiry}}
```

parse and identify a reply. The `UDIInfo` carries vendor id, family code, family-member code, and software revision; callers can pass those descriptors to `resolve_profile` to select the matching profile. Explicit DSL device declarations resolve their named profile directly.

## Built-in profiles

The `neume-devices` test fixtures include representative Elektron,
Novation, and generic profiles. Projects can supply any number of
profiles under their own `devices/` directory.

## See also

- [Reference: bus targets (device)](./bus-targets.md#device)
- [Reference: declarations (device)](./declarations.md#device)
- [How-to: register a device profile](../how-to/register-device.md)
- Implementation: [`crates/neume-devices/`](https://github.com/neume-lang/neume/tree/main/crates/neume-devices).
