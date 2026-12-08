# Transform catalogue

A pattern transform takes a `Pattern<MidiEvent>` and returns another
pattern. Use `pattern |> transform` to apply it. The signatures below
show the DSL arguments in positional order.
[Composition operators](./composition-operators.md) ·
[Transform registry](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/instances.rs)

## Catalogue (thirty-three registered transforms)

### `transpose(semitones: i32)`
Shift every event's pitch by `semitones`. Negative numbers transpose down. Source: [`instances.rs#Transpose`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/instances.rs).

### `octave(octaves: i32)`
Shift every event by `octaves * 12` semitones. Convenience over `transpose`.

### `delay(bars: i32)`
Shift the pattern forward by `bars` bars. The span grows by the offset so subsequent `>>` concatenations stay synced.

### `repeat(n: u32)`
Concatenate `n` copies of the pattern. Span becomes `n * input_span`.

### `channel(n: u32)`
Route every event to MIDI channel `n` (`n & 0xF`). Use to redirect a voice's events to a different channel mid-chain.

### `humanize(timing_ticks: u32, velocity: u32, [seed: u64])`
Uniform noise up to `timing_ticks` in timing and up to `velocity`
in velocity. A seed fixes the random stream explicitly. Otherwise the
registered transform derives it from the composition's seed and its
occurrence. [Registered transform](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/instances.rs)

### `swing(swing_ticks: i32, [grid: i32 = ppq])`
Shift events on odd positions of `grid`-tick subdivisions by `swing_ticks`. With the default grid (one PPQ = quarter), `swing(15)` produces a classic shuffle at 480 PPQ. Source: [`swing.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/swing.rs).

### `fade_in(start_bar: i32, end_bar: i32, min_velocity: u32)`
Linear velocity fade from `min_velocity` to full across `[start_bar, end_bar)`. Events before `start_bar` are clamped to `min_velocity`. Source: [`fade.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/fade.rs).

### `fade_out(start_bar: i32, end_bar: i32, min_velocity: u32)`
Mirror of `fade_in`: linear fade to `min_velocity` across the window.

### `velocity_arc(start_bar: i32, end_bar: i32, peak_bar?: i32, min_scale?: f64)`
Crescendo-decrescendo: ramp from `min_scale` of velocity at the edges to full at `peak_bar`. `peak_bar` defaults to 60% of the window; `min_scale` defaults to 0.5.

### `vinyl_drift(amount: u32, [seed: u64])`
Tape / vinyl-style pitch and timing wobble. `amount` controls magnitude.

### `strip(start_bar: i32, end_bar: i32)`
Delete every event in `[start_bar, end_bar)`. Used to punch silence into a window. Source: [`strip.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/strip.rs).

### `accent(velocity_offsets: [i32], [grid: i32 = ppq/4], [strength: f64 = 1.0])`
Apply a cyclic velocity-offset pattern across successive grid cells, resetting at each bar. For example, `accent([8, -3, 2, -2], 480, 0.65)` emphasizes the first quarter-note cell and relaxes the next when PPQ is 480. `strength` blends between the original velocity and the full offsets.

### `ghost(positions: [i64], velocity: u32, [grid: i32 = ppq/4], [duration_ticks: i64])`
Insert low-velocity hits at the given grid positions per bar. Ghost notes inherit the bar's modal pitch. Source: [`ghost.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/ghost.rs).

### `grace(probability: f64, interval: i32, [pre_ticks: i64], [velocity_drop: i32 = 20], [direction: :above|:below|:either], [seed: u64])`
With probability `probability`, add a grace note `interval` semitones from each primary event, placed `pre_ticks` before the event and dropped `velocity_drop` in velocity. `direction` chooses whether the grace note sits `:above`, `:below`, or `:either` side of the target (default `:above`). Source: [`grace.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/grace.rs).

### `approach(target_pos: i64, [offset: i64 = ppq/4], [velocity: f64 = 60], [duration: i64 = ppq/4], [every: i64 = 1], [direction: i32 = -1])`
Insert a chromatic approach tone `offset` ticks before the event at `target_pos`, one every `every` bars. `direction` (`-1` below, `+1` above) sets the approach side; `velocity` and `duration` shape the inserted tone. Source: [`approach.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/approach.rs).

### `phrase(contour: :SYM, length_bars: u32, strength: f64)`
Apply a phrase contour to event velocity over a window of `length_bars`. Contours: `:breathe` (sine in and out), `:swell` (slow rise, fast tail), `:accent_one` (single-bar accent), and the others defined in [`crates/neume-pattern-transform/src/dynamic.rs#DynamicShape`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/dynamic.rs). `strength` is the fractional swing on velocity.

### `noise(target: :SYM, [amplitude: f64 = 1.0], [seed: u64])`
Uniform noise on a chosen axis: `:onset`, `:velocity`, `:pitch` (default `:velocity`). Used internally by `humanize`.

### `push_pull(offsets: [(i32, i32)], [grid_ticks: i32 = ppq/4])`
Per-beat micro-timing displacement: a list of `(beat_index, tick_offset)` tuples; events landing on each beat of the `grid_ticks` grid shift by that tuple's tick offset. The microhouse `el_bass` transform is `push_pull([(0, -3), (1, 2), (2, -2), (3, 1)], 6)`.

### `color(notes: [i32], chance: f64, [seed: u64])`
Probabilistic note substitution: with probability `chance`, replace an event's pitch with one of the integer pitches drawn uniformly from `notes`.

### `density(notes: [u8], grid: i32, density: f64, velocity: u32, [seed: u64])`
Deterministic-per-seed pattern emission. Generates `density`-fraction of the grid positions filled with the given notes at the given velocity.

### `note_walk(step: i32, [lo: i32, hi: i32], [seed: u64])`
Walk each event's pitch by `±step` semitones, reflecting off the `[lo, hi]` bounds. Unlike `random_walk`, it preserves the input pattern's rhythm and only drifts the pitches. Source: [`note_walk.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/note_walk.rs).

### `punctuate(strokes, bindings, [strength: f64 = 1.0])`

Generate explicit cycle-punctuation strokes. `strokes` contains
`(phase, level-or--1, :stroke, velocity)` tuples and `bindings` contains
`(:stroke, pitch, channel)` tuples. Package or genre lookup expands named
punctuation into these generic arguments before registry dispatch.

### `role(name, phases, rule)`

Select or derive one interlocking ensemble role over the active cycle.
Supported rules are complement phases, cyclic offset, scale-neighbor motion,
and delayed answers. Parameterized rules are tuples such as
`(:offset, 1)`, `(:neighbor, -2)`, and
`(:answer, 2, (:neighbor, 7))`; `:complement` is the only parameter-free
rule. A selected package expands its named role scheme into the explicit
phase/rule arguments.

### `euclid(k, n, [rotation = 0], [note = 60], [velocity = 96])`

Generate a Bjorklund-distributed onset pattern with `k` hits over `n` steps.
The step count is bounded to `1..=64`; the active span determines the grid.

### `onsets(mask, [note = 60], [velocity = 96])`

Generate events from a binary onset carrier. `mask` may be a non-negative
integer, a binary string, or a numeric zero/nonzero list.

### `row(pitch_classes, [tick_grid], [register_floor = 60], [edo = 12])`

Realize an ordered EDO degree series. With no `tick_grid`, an existing subject
supplies the rhythm skeleton; an empty subject receives an evenly spaced
skeleton. Ordering and repeated members are preserved.

### `series(operation, [parameter = 0], [edo = 12])`

Apply a registered serial operation to the subject's ordered pitch-class
carrier. Operations are `:t`, `:i`, `:r`, `:ri`, and `:m`; multiplication
requires a unit parameter.

### `quantize(frame)`

Quantize each pitch to the selected directional modal frame. Local melodic
direction chooses the ascending or descending degree carrier. The scheduler
resolves the frame and supplies its exact EDO degree data.

### `mode_walk(frame, [step = 1], [seed])`

Walk through a directional modal frame while preserving the subject's rhythm
and expression. Random direction choices use the standard deterministic seed
path.

### `laya(numerator, [denominator = 1])`

Apply a positive rational density level inside each active cycle while keeping
the cycle duration fixed. The mechanism accepts non-integer ratios without
rounding them to a repetition count.

### `transition(profile, logical_role)`

Bind one composition voice to a logical role in a registered structural
transition profile. Pattern evaluation preserves the voice until every role
binding is known. The scheduler then applies the profile's coordinated tempo
flow, staged density, role participation, punctuation behavior, and leadership
cues and retains package provenance as evidence.

The transform takes two symbols. For example,
`transition(:returning_light_expansion, :elaboration)` binds the current voice
to that profile's elaboration role. Missing, duplicate, or unknown roles are
errors. The recipe registry resolves the profile name.

### `ornament(family, [tuning], [parameters...])`

Expand each host note through the named ornament family. Parameters may be
`(name, value)` tuples; numeric positional values map to `depth`, `rate`,
`steps`, and `bend_range`. The complete library bridge also returns the
pitch-bend stream; the ordinary pattern transform returns its note component.

## Library functions, not registered as DSL transforms

The following functions exist in `neume-pattern-transform` but are not
registered in `default_registry`, so they are not callable by name in a `|>`
pipe (`instances.rs#default_registry`). They emit event streams that do not
compose with the `Pattern<MidiEvent>` pipeline.

### `glide(from: u8, to: u8, over: i32)`
Low-level pitch-bend glide from one pitch to another over a number of ticks.
For target-independent curves, explicit approximation, MPE allocation, and
inspectable evidence, use the
[continuous pitch gesture API](./pitch-gestures.md).

### `random_walk(step: i32, range: (i32, i32), period: u32, [seed: u64])`
A random walk over a value range, emitting a continuous CV / pitch-bend sequence for parameter automation.

## Composition

Transforms are themselves chainable. `transform NAME = __in__ |> A |> B |> C` defines a composite transform equivalent to `pattern |> A |> B |> C`. The `__in__` placeholder is required syntax for the transform-as-pipe form.

```neume
transform micropocket = __in__ |> swing(7, 16) |> humanize(4, 3) |> velocity_arc(0, 16, 10, 0.82)
```

The composite is itself a `PatternTransform` registered under the name
`micropocket` and usable in any pipe position.

## Law boundary

The built-in catalogue exposes one-way
`Pattern -> Pattern` operations through the `PatternTransform::apply`
interface. That interface has no `get` and `put`, so the asymmetric lens laws
GetPut, PutGet, and PutPut do not apply to it. Built-ins have
operation-specific tests.

The checker at
[`crates/neume-dsl/src/transform_checks.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/transform_checks.rs)
checks recoverability, complement disjointness, and single-use rebinding for
long-form one-way rewrites. Round-trip laws require a separately defined bidirectional operation. See
[Transforms, lenses, and round-trip evidence](../explanation/semantics/06-transforms-and-optics.md).

## Long-form transform declarations

Beyond composite transforms, the DSL has a long-form transform declaration for *bridge transforms* between two sorts:

```text
transform NAME : SOURCE_SORT -> TARGET_SORT where
  PATTERN_LHS -> PATTERN_RHS
  ...
  complement
    LINE
    ...
```

Used to bridge two traditions or two schema variants. The `complement` clause
lists information the transform does not emit but records explicitly for
inspection and migration tooling. The declaration defines a one-way rewrite.
[Transforms, lenses, and round-trip evidence](../explanation/semantics/06-transforms-and-optics.md)

## See also

- [Reference: composition operators](./composition-operators.md)
- [Tutorial: drums chapter](../tutorials/03-microhouse/02-drums.md) for a worked use of `humanize`, `swing`, `ghost`, `velocity_arc`, `vinyl_drift`, `push_pull`, `phrase`.
- [Tutorial: fugue and MIDI effects](../tutorials/12-fugue-midi-effects/index.md) for an audible comparison of pitch, velocity, timing, and note-insertion transforms.
- [Explanation: transforms, lenses, and round-trip evidence](../explanation/semantics/06-transforms-and-optics.md)
- Implementation: [`crates/neume-pattern-transform/src/instances.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-pattern-transform/src/instances.rs).
