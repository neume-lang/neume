# Patterns and events

Finite patterns carry the events of a scheduled voice. Random-access
queries describe events over a requested tick range. Both use the
core's event timing convention.

## Surface

Mini-notation places tokens in a sequence. [Mini-notation reference](../../reference/mini-notation.md)

$$
\mathsf{Mini} ::= \mathsf{Token}\,(\mathsf{Token})^*
$$

where

$$
\mathsf{Token} ::= \mathsf{Word} \mid \tilde{}\, \mid \mathsf{Token}*N \mid \mathsf{Token}/N \mid \mathsf{Token}@N \mid [\mathsf{Token}\,\ldots]
$$

`Word` can be a drum alias, a MIDI note number, a spelled pitch, or a
degree in the active tonal frame.

## Abstract syntax

`MiniNode` uses `Group` for both the outer sequence and bracketed
subgroups. `Token` keeps the source text and byte offset until pitch
or drum resolution. `Repeat`, `Slow`, and `Elongate` wrap a child.
Template holes survive parsing and require a solver-aware consumer.
[Mini-notation AST](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs)

## Semantic domain

The core's `Pattern<MidiEvent>` stores a list of events sorted by onset.
The DSL carries the span used to position patterns when it interprets
sequential composition.

## Interpretation

For a sequence over a span of $S$ ticks, a child with weight $w_i$
gets an ideal span of $S w_i / \sum_j w_j$. Each child receives the
whole ticks of its share first. Any leftover ticks go to the largest
fractional remainders, with earlier children winning ties. Ten ticks
split across three equal children give spans of four, three, and
three ticks. `@N` changes the weight of a child within its group.

A rest consumes its share without emitting an event. A repeat `*N`
divides its share among $N$ copies. A bracketed group divides its
share recursively. An ordinary pitch token emits one event with its
assigned onset, its slot duration with a minimum of one tick, and the
voice's velocity and channel. Finite mini-notation gives `/N` the same
slot as its child. The multi-bar `pattern` form places its strings in
successive bars.

## Sequential composition

The DSL operator `>>`:

$$
\llbracket p_1 \mathsf{>>} p_2 \rrbracket = (\mathrm{events}_1 \cup \mathrm{shift}(\mathrm{events}_2, \mathrm{span}_1),\ \mathrm{span}_1 + \mathrm{span}_2).
$$

This is associative with identity $\mathsf{empty} = ([], 0)$.
$(\mathsf{Pat}, \cdot, \mathsf{empty})$ is a monoid over the declared finite
pattern carrier.

## Parallel stack

The DSL operator `||`:

$$
\llbracket p_1 \mathsf{||} p_2 \rrbracket = (\mathrm{events}_1 \cup \mathrm{events}_2,\ \max(\mathrm{span}_1, \mathrm{span}_2)).
$$

After canonical event ordering, this operation is associative and commutative,
with $\mathsf{empty}$ as its identity.
$(\mathsf{Pat}, \otimes, \mathsf{empty})$ is therefore a commutative monoid
under that equality.

## The interchange law

For four patterns $a, b, c, d$:

$$
(a \otimes b) \cdot (c \otimes d) = (a \cdot c) \otimes (b \cdot d)
$$

This holds modulo span-padding: when $\mathrm{span}(a) = \mathrm{span}(b)$ and $\mathrm{span}(c) = \mathrm{span}(d)$. When spans differ, the schedule pass pads the shorter side with empty span; the interchange holds for the padded version.

The implementation checks interchange of the two monoid operations at
equal spans, including spans made equal by padding. A monoidal category
would also need a category and a morphism composition.

## Soundness

Tests compare finite and hierarchical timing for nested subdivision,
weights, and repeats. The scheduler fixture parses a weighted voice
and checks the note-on and note-off ticks across several dispatch blocks.
[Mini-notation tests](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs) ·
[Scheduler fixture](https://github.com/neume-lang/neume/blob/main/crates/neume-live/tests/mini_notation.rs)

## Random-access queries

`QueryPattern<E>` accepts a half-open tick range and returns events
whose onsets fall inside it. Repeatable finite patterns and sampled
`SignalSpec` controls can be lifted into this API. The engine uses
these queries when it prepares MIDI CC, pitch-bend, and channel-pressure
events. Preparation aligns sample ticks globally, then quantizes their
values before they reach the scheduler. A five-tick waveform sampled
every three ticks repeats on its sample grid every fifteen ticks.
The DSL schedules mini-notation through the finite pattern path.
[Core query implementation](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/query.rs) ·
[MIDI signal preparation](https://github.com/neume-lang/neume/blob/main/crates/neume-engine/src/signal_events.rs)

Rational scaling rounds the absolute start and end down independently.
For example, doubling playback speed moves the note from tick 1 to
tick 2 onto ticks 0 to 1. The duration comes from subtracting the new
start from the new end. Splitting a query window at any tick preserves
the same onsets and durations as querying it whole when the source
query also satisfies this law.

For a normalized positive time factor $n/d$ and source period $p$, the
transformed period is $pn/\gcd(p,d)$ ticks when it fits `Ticks`. This is
the translation over enough source cycles for the shift to be integral.
For example, scaling a three-tick cycle by $1/2$ gives onsets 0, 1, 3,
and 4 from source onsets 0, 3, 6, and 9. The resulting three-tick period
includes both fractional phases.

## See also

- [Reference: mini-notation](../../reference/mini-notation.md)
- [Reference: composition operators](../../reference/composition-operators.md)
- Implementation: [`crates/neume-dsl/src/mini.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs), [`crates/neume-core/src/pattern.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/pattern.rs).
