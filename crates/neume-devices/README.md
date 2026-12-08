# neume-devices

`neume-devices` turns information about musical hardware into a device
profile a score can refer to.

> **Status:** Neume is prerelease. Public APIs and profile formats may change
> without compatibility layers.

## Purpose

A profile names hardware ports, channels, and controls. You can give
CC 70 a filter control name. The resolver matches the device's reported
identity against the registered profiles.

## Highlights

- USB, MIDI-port, and universal-device-inquiry identity.
- Named input and output roles.
- Channel layouts and CC tables.
- Capability projection for bends, tuning, polyphony, and related features.
- Default-mediated profile composition.

## Use

For a `.neu` score, write a TOML profile in `devices/` and give an instance
of it a name in a `device` declaration. Rust callers can load a profile and
insert it into a `DeviceRegistry`. The loading tests show a complete profile
and check how its local path supplies the registry name.
[Write and register a profile](../../book/src/how-to/register-device.md) ·
[Loading tests](tests/load.rs)

## Boundaries

The profile describes how the device is addressed. The runtime discovers
and opens the actual ports, then uses those addresses for playback.

## Documentation

See [Register a device](../../book/src/how-to/register-device.md) and the
[device-profile reference](../../book/src/reference/device-profiles.md).

[MIT license](../../LICENSE)
