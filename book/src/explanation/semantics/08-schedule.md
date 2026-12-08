# Schedule and transport

## Surface

The schedule combines patterns with the following forms.

```text
PATTERN >> PATTERN                  -- sequential
PATTERN || PATTERN                  -- parallel
PATTERN |> repeat(N)                -- repeat N times
PATTERN |> rest(N)                  -- rest for N bars (used at voice scope)
PATTERN |> strip(LO, HI)            -- remove events in [LO, HI) bar window
PATTERN |> fade_in(LO, HI, MIN_VEL) -- linear velocity fade-in
PATTERN |> fade_out(LO, HI, MIN_VEL)
```

The runtime concepts (`Transport`, `Scheduler`) underlying the engine.

## Abstract syntax

The schedule pass produces, per voice:

```rust,ignore
struct VoiceSchedule {
    name: String,
    bus: BusName,
    pattern: Pattern<MidiEvent>,
}
```

## Semantic domain

A *schedule* is a map from voice names to patterns:

$$
\mathsf{Schedule} = \mathsf{Ident} \rightharpoonup \mathsf{Pattern}\,\mathsf{MidiEvent}.
$$

A *transport state* is a tick position plus a tempo map plus a play / pause flag:

$$
\mathsf{Transport} = \mathsf{Tick} \times \mathsf{TempoMap} \times \mathsf{Bool}.
$$

A *tempo map* is

$$
\mathsf{TempoMap} = \mathsf{Tick} \rightharpoonup \mathsf{Bpm}.
$$

The tempo map stores explicit points and interpolates between them linearly or with a named `Ease` curve.

## Interpretation: the combinators

### `>>`

$$
\llbracket p_1\,\mathsf{>>}\,p_2 \rrbracket = (\mathrm{events}_1 \cup \mathrm{shift}(\mathrm{events}_2, \mathrm{span}_1),\ \mathrm{span}_1 + \mathrm{span}_2).
$$

Associative; identity is `rest(0)`.

### `||`

$$
\llbracket p_1\,\mathsf{||}\,p_2 \rrbracket = (\mathrm{events}_1 \cup \mathrm{events}_2,\ \max(\mathrm{span}_1, \mathrm{span}_2)).
$$

Commutative, associative.

### `repeat(N)`

$$
\llbracket p\,\mathsf{|>}\,\mathsf{repeat}(N) \rrbracket = \bigcup_{i=0}^{N-1} \mathrm{shift}(p,\ i \cdot \mathrm{span}(p)),\ \mathrm{span}\,=\,N \cdot \mathrm{span}(p).
$$

### `rest(N)`

`rest(N)` is not really a transform application but a primitive at the voice level:

$$
\llbracket \mathsf{rest}(N) \rrbracket = ([],\ N \cdot \mathrm{BAR}).
$$

When chained with `>>`, `rest(N)` skips $N \cdot \mathrm{BAR}$ ticks before the next pattern.

### `strip(LO, HI)`

$$
\llbracket p\,\mathsf{|>}\,\mathsf{strip}(L, H) \rrbracket = (\{e \in \mathrm{events}(p) : e.\mathrm{start} \notin [L \cdot \mathrm{BAR},\ H \cdot \mathrm{BAR})\},\ \mathrm{span}(p)).
$$

Span is preserved.

### `fade_in(LO, HI, MIN)`

$$
\llbracket p\,\mathsf{|>}\,\mathsf{fade\_in}(L, H, m) \rrbracket = \mathrm{events\_with\_velocity}(p, \phi),\ \mathrm{span}(p)
$$

where

$$
\phi(e) =
\begin{cases}
m & \text{if } e.\mathrm{start} < L \cdot \mathrm{BAR} \\
e.\mathrm{velocity} & \text{if } e.\mathrm{start} \ge H \cdot \mathrm{BAR} \\
\max(m,\ \lfloor e.\mathrm{velocity} \cdot \frac{e.\mathrm{start} - L \cdot \mathrm{BAR}}{(H - L) \cdot \mathrm{BAR}}\rfloor) & \text{otherwise}.
\end{cases}
$$

### `fade_out(LO, HI, MIN)`

Symmetric:

$$
\phi(e) =
\begin{cases}
e.\mathrm{velocity} & \text{if } e.\mathrm{start} < L \cdot \mathrm{BAR} \\
m & \text{if } e.\mathrm{start} \ge H \cdot \mathrm{BAR} \\
\max(m,\ \lfloor e.\mathrm{velocity} \cdot \frac{H \cdot \mathrm{BAR} - e.\mathrm{start}}{(H - L) \cdot \mathrm{BAR}}\rfloor) & \text{otherwise}.
\end{cases}
$$

## The transport's interpretation

A *transport step* advances the tick by $\Delta$ samples. Tick / sample conversion uses the tempo map:

$$
\Delta_{\mathrm{tick}} = \Delta_{\mathrm{samples}} \cdot \frac{\mathrm{bpm}(\mathrm{tick}_{\mathrm{cur}})}{60} \cdot \frac{\mathrm{PPQ}}{\mathrm{sample\_rate}}.
$$

When the tempo changes between $\mathrm{tick}_{\mathrm{cur}}$ and $\mathrm{tick}_{\mathrm{cur}} + \Delta_{\mathrm{tick}}$, the conversion uses the tempo at the *start* of the block; the per-block discretisation introduces a sub-millisecond drift that is negligible at standard BPM ranges.

## The scheduler's drain

The scheduler at [`crates/neume-engine/src/scheduler.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-engine/src/scheduler.rs) drains events whose start tick falls in a given range:

$$
\mathrm{drain}(s, [t_0, t_1)) = \{e \in s : t_0 \le e.\mathrm{start} < t_1\}.
$$

The drain is performed per voice, so the order is "left-to-right" within a voice and "left-to-right by voice index" across voices. The audio thread receives the drain results as a flat event list ordered by start tick.

## Sampling a gesture at the bar start

For a session bar of length $B$ ticks, a downbeat is a multiple of $B$.
The output callback deals with downbeats in its half-open window
$[t_0,t_1)$. A boundary at $t_1$ belongs to the next window. The callback
uses the same tick-to-frame interpolation for a macro's parameter
event as for a scheduled event.

A MIDI binding takes the most recent CC value. A CV binding reads a new
measurement $x$ published by the capture callback. Given calibration
endpoints $a$ and $b$, it uses

$$
mathrm{round}left(127 cdot mathrm{clamp}_{[0,1]}
  left(rac{x-a}{b-a}
ight)
ight).
$$

The table step consumes that integer and the current state. A scene
output queues a launch at the selected downbeat. The built-in send
effect renders up to the parameter event before applying its value.
The physical capture and transport have their own callback timing. CV
sampling uses the latest available measurement at the scheduling boundary.
[CV calibration](../../how-to/route-cv-in.md) ·
[Audio clocks](../audio-clock-domains.md#which-clock-a-cv-gesture-uses)

## Soundness

The schedule pass at [`crates/neume-dsl/src/schedule.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/schedule.rs) implements the combinators. The proptest harness at [`crates/neume-dsl/tests/`](https://github.com/neume-lang/neume/tree/main/crates/neume-dsl/tests) verifies the algebraic laws:

- Monoid: $(p_1 \cdot p_2) \cdot p_3 = p_1 \cdot (p_2 \cdot p_3)$ and $p \cdot \mathsf{empty} = p$ and $\mathsf{empty} \cdot p = p$.
- Commutative monoid for `||`: $p_1 \otimes p_2 = p_2 \otimes p_1$ and $(p_1 \otimes p_2) \otimes p_3 = p_1 \otimes (p_2 \otimes p_3)$.
- Interchange (modulo span padding): $(a \otimes b) \cdot (c \otimes d) = (a \cdot c) \otimes (b \cdot d)$.

## What is intentionally not modelled

- **Tempo-aware transform semantics**: transforms operate on tick-keyed events; when the tempo changes mid-pattern the transform does not adapt. The fade and strip computations use bar-units which are tempo-independent.
- **Live tempo automation**: the formal semantics treats tempo as a static map. At runtime the `param tempo.bpm = lfo(...)` form drives tempo changes; the formal extension is a generalisation to a tempo *function* (rather than a piecewise map).
- **Sample-accurate sub-tick scheduling**: the runtime quantises event start ticks to the nearest tick; the formal semantics permits real-valued ticks but the implementation rounds.

## See also

- [Reference: composition operators](../../reference/composition-operators.md)
- [Reference: transform catalogue](../../reference/transforms.md)
- [Explanation: scheduling and real-time safety](../scheduling-and-rt-safety.md)
- Implementation: [`crates/neume-dsl/src/schedule.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/schedule.rs), [`crates/neume-engine/src/scheduler.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-engine/src/scheduler.rs).
