# Composition operators

Three binary operators compose patterns into larger patterns. Each is implemented as a method on `Pattern<MidiEvent>` in [`crates/neume-core/src/pattern.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/pattern.rs) and surfaced in the DSL grammar at the precedence tier shown.

| Operator | Name | Tier | Type |
| --- | --- | --- | --- |
| `\|>` | Pipe (transform application) | 1 | `Pattern -> Transform -> Pattern` |
| `>>` | Sequential composition | 2 | `Pattern -> Pattern -> Pattern` |
| `\|\|` | Parallel stack | 3 | `Pattern -> Pattern -> Pattern` |

Without parentheses, `||` binds tightest, then `>>`, then `|>`.

## `|>` (pipe)

```text
PATTERN |> TRANSFORM
```

Applies `TRANSFORM` to `PATTERN`. Equivalent to a unary function call: `TRANSFORM(PATTERN)`. Chains left to right:

```neume
voice kick on drums = "bd ~ bd ~" |> humanize(4, 3) |> swing(7, 16)
```

is `swing(humanize("bd ~ bd ~", 4, 3), 7, 16)`. Mathematical reading: function composition, with the data coming first.

A transform itself can be defined via pipe with the placeholder `__in__`:

```neume
transform groove = __in__ |> humanize(4, 3) |> swing(7, 16)
```

This makes `groove` a transform equivalent to `humanize(_, 4, 3) |> swing(_, 7, 16)`, where `_` is the placeholder for the pattern being piped in.

## `>>` (sequential composition)

```text
PATTERN_A >> PATTERN_B
```

Plays `PATTERN_A` then `PATTERN_B`. The output pattern's span is the sum of the inputs' spans. The schedule pass shifts `PATTERN_B`'s start ticks by `PATTERN_A`'s span.

```neume
let intro = "bd ~ ~ ~"          # one bar
let main  = "bd ~ bd ~"         # one bar
voice kick on drums = intro >> main >> main >> main >> main
```

`>>` is associative: `a >> (b >> c) = (a >> b) >> c`. The identity is `rest(0)` (zero-length silence).

Combined with `repeat(N)`:

```neume
voice kick on drums = "bd ~ bd ~" |> repeat(4)
```

`repeat(N)` is `pattern >> pattern >> ... >> pattern` (N copies).

## `||` (parallel stack)

```text
PATTERN_A || PATTERN_B
```

Plays `PATTERN_A` and `PATTERN_B` simultaneously. The output pattern's span is the maximum of the inputs' spans. Both patterns play from tick 0.

```neume
let kick_and_hat = "bd ~ bd ~" || "hh*8"
```

plays two kicks over eight hi-hat hits in one bar. To build a chord with
harmonic structure, use a theory package's sonority constructor and
realizer.

A stacked pattern of unequal-length pieces is also valid. The longer input
sets the stack's span; the shorter input plays once from tick zero and then
leaves silence. Repetition is always explicit through `repeat(N)`, `cycle`, or
`loop`.

## Sequencing and stacking together

```neume
voice kick on drums = ("bd bd" || "sd ~") >> ("bd ~" || "~ sd")
```

A two-bar pattern: bar 1 plays two kicks and a snare; bar 2 plays one kick and one snare. The sequencing `>>` operates on the two stacks as a unit.

## Pipe through a sequence

```neume
voice line on synth = ("a4 b4 c5" >> "d5 c5 b4") |> humanize(4, 3) |> swing(7, 16)
```

The sequenced pattern is piped through two transforms. Parentheses around `>>` keep precedence clear.

## Accumulate a transform with `scan`

```neume
let phrases = 4
voice lead on default = "60 62" |> scan(phrases, transpose(2))
```

The first term is the original phrase. Each subsequent term applies the
step to its predecessor. The four terms above contain `60 62`, `62 64`,
`64 66`, and `66 68`. Neume joins them in that order using each term's
declared duration, including any silence. Use `compose(...)` as the step
to apply multiple transforms per term. You can write the same call as
`scan(count=phrases, step=transpose(2))`.

The count must be a whole number from 1 to 64. One scan can return at
most 262,144 note events. Nested scans share a limit of 4,096 step
applications. Put transforms that emit pitch-bend gestures after the scan.
Neume prepares the result before playback. Stochastic steps with no
explicit seed get a distinct, reproducible seed path for each application.

## Comparison with Tidal Cycles

In Tidal Cycles, the operators are:

| Tidal | Neume |
| --- | --- |
| `#` (compose patterns) | `|>` (apply transform) (closest analogue) |
| `<>` (alternate in cycles) | not directly supported (use `>>` of multiple bars) |
| `cat` (concatenate within one cycle) | `>>` |
| `stack` (parallel) | `||` |
| `slow N`, `fast N` | `slow(N)`, `fast(N)` transforms |

Neume's `Pattern` is an eager event list. The expression operators
produce finite spans, including the bounded repetitions of
`loop forever` and `cycle`. A live clip can keep repeating when the
launcher requeues it. [Streams](expressions.md#streams) · [Loop declarations](declarations.md#loop)

## See also

- [Reference: mini-notation](./mini-notation.md)
- [Reference: transform catalogue](./transforms.md) for the transform functions used with `|>`.
- [Reference: expressions](./expressions.md) for the precedence table.
- Implementation: [`crates/neume-core/src/pattern.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/pattern.rs).
