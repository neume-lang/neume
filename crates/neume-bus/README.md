# neume-bus

`neume-bus` describes routes whose ports have kinds, e.g. MIDI or audio. You
can check the wiring before opening any device.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

A `TypedBus` can end in a named sink or a typed hole for another bus.
Series and parallel forms connect subroutes. Fill a MIDI hole with a
route of the same kind.

## Highlights

- Typed `PortKind`, `Port`, and `TypedBus` values.
- Series, parallel, sink, and open-hole routing forms.
- `TypedBusOperad` with per-color identities and profile-checked substitution.
- Bounded exhaustive colored-operad law checks.
- Separate validation for internal junction compatibility.

## Use

Use `TypedBusOperad` when you're building a route from smaller routes. Here
we compose a MIDI identity with one named sink. An identity has one hole
and leaves the route you put there unchanged.

```rust
use neume_bus::{PortKind, TypedBus, TypedBusOperad};
use neume_cat::ColoredOperad;

let hole = TypedBusOperad::identity(&PortKind::Midi);
let sink = TypedBus::Sink { name: "keys".into(), kind: PortKind::Midi };
assert_eq!(TypedBusOperad::compose(&hole, &[sink.clone()]), Some(sink));
```

For the accepted routing laws and what their finite test covers, see the
[operad test](https://github.com/neume-lang/neume/blob/main/crates/neume-bus/tests/operad_check.rs). The foundational library set includes
`neume-bus`. Use the same release of `neume-cat` for its operad traits.

## Boundaries

The route is a value. Give it to an application or runtime to discover devices,
open the resulting MIDI or audio connection, or update a live session.

## Documentation

See [Bus targets and routing](https://github.com/neume-lang/neume/blob/main/book/src/reference/bus-targets.md) and the
[crate map](https://github.com/neume-lang/neume/blob/main/book/src/reference/crate-map.md).

[MIT license](https://github.com/neume-lang/neume/blob/main/LICENSE)
