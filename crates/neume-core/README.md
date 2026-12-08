# neume-core

`neume-core` contains musical values such as events, patterns, and
compositions. Their time coordinates are integer ticks.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

A `Pattern<E>` holds events in onset order. Pattern operations such as
shifting work across event types. `MidiEvent` adds pitch, velocity, and
channel to an event.

## Highlights

- Generic `Pattern<E>`, `Voice<E>`, `Section<E>`, `Composition<E>`, and
  `Album<E>` carriers.
- Validated ticks, meters, timeline segments, source spans, and stable event
  identities.
- Concrete `MidiEvent`, annotated event, pitch-bend, decoration, and control
  values.
- Target-independent `PitchGesture` curves with stable identity, validated
  capabilities, explicit approximation, and realization evidence.
- Panproto schemas and migrations for core event and timeline carriers.

## Use

Here is middle C for one quarter note. Shift the pattern by one beat and
compare the two onset ticks. Shifting gives you a new pattern.

```rust
use neume_core::{Event, MidiEvent, Pattern, QUARTER};

let event = MidiEvent::new(0, QUARTER, 60, 90, 0).expect("valid note");
let phrase = Pattern::from_events([event], "lead");
let delayed = phrase.shift(QUARTER);
assert_eq!(phrase.events()[0].start_tick(), 0);
assert_eq!(delayed.events()[0].start_tick(), QUARTER);
```

`MidiEvent` uses channels `0` through `15`, so `0` here is the first one.
`neume-core` is part of the public foundational library set.
[Event definitions](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/event.rs) · [Pattern operations](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/pattern.rs)

## Boundaries

Use these values directly in Rust. The DSL builds them from source, and the
engine schedules them for playback. A structural package can construct them
when it realizes a target.

## Documentation

See [Patterns and events](https://github.com/neume-lang/neume/blob/main/book/src/explanation/semantics/05-patterns.md),
[continuous pitch gestures](https://github.com/neume-lang/neume/blob/main/book/src/reference/pitch-gestures.md), and
the [crate map](https://github.com/neume-lang/neume/blob/main/book/src/reference/crate-map.md).

[MIT license](https://github.com/neume-lang/neume/blob/main/LICENSE)
