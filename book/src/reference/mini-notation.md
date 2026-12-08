# Mini-notation

A *mini-notation string* is a double-quoted pattern. In `"bd ~ bd ~"`,
the bass drum sounds twice and each tilde marks a rest.
[Mini-notation parser](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs)

Neume borrows the single-bar forms below from Tidal Cycles [@mclean2010tidal]
and Strudel [@roos2023strudel].

## Surface

| Form | Meaning |
| --- | --- |
| `bd`, `cp`, `sn`, ... | Drum sample name. Resolved through the drum-alias table (below). |
| `60`, `38`, `91`, ... | MIDI note number directly. |
| `c4`, `Bb-1`, `g#3`, `db5` | Pitched note. Case-insensitive letter, optional accidental (`#`, `s`, `b`), required octave (positive or negative). |
| `^1`, `^2`, `^8`, ... | Degree in the active `@scale`, relative to `@root`; degrees continue across periods. |
| `~` | Rest. Consumes a slot, emits no event. |
| `a b c` | Sequence. The tokens share the bar by weight. Each token has weight one by default. |
| `[a b c]` | Subdivision. The contents share the enclosing slot by weight. |
| `a*N` | Repeat. The token plays `N` times within its slot. |
| `a@N` | Elongation. Assign the token or group a positive whole-number weight `N`. |
| `a/N` | Slowdown syntax. In a finite Neume bar, this plays the token in its assigned slot. |

A `"..."` string occupies one bar in the program's `@meter`. In 4/4,
four equal top-level tokens fill one quarter note each, and eight fill
one eighth note each. Brackets subdivide a slot. Use a `pattern` block
for multiple bars.

```neume
voice phrase with synth :pluck = pattern [
  "^1 ^2 ^3 ^5"
  "^5 ^4 ^2 ^1"
]
```

## Examples

```text
"bd ~ bd ~"             -- four-on-the-floor with rests on 2 and 4 (two kicks per bar)
"bd bd bd bd"           -- four-on-the-floor with kicks on every quarter
"hh*8"                  -- eight hi-hats per bar (eighth notes)
"hh*16"                 -- sixteen (sixteenths)
"~ [bd bd] ~ ~"         -- four-slot bar, slot 2 is two kicks (a flam)
"c4 e4 g4 c5"           -- C major arpeggio (quarter notes)
"a4*3 ~ b4"             -- three A's then a rest then a B, with the A's squeezed into one slot
"c4@2 [e4@2 g4] c5"    -- C for half a bar, E and G share the next quarter 2:1, then high C
"~ ~ ~ ~ ~ ~ ~ ~ ~ ~ 37 ~ ~ ~ ~ ~"  -- sixteen-slot bar, single rim hit at slot 11
```

## Drum alias table

The full table from `mini.rs`:

| Alias | MIDI pitch | Drum |
| --- | --- | --- |
| `bd`, `kick` | 36 | Bass drum |
| `sd`, `sn`, `snare` | 38 | Snare |
| `rim`, `sidestick` | 37 | Rim shot / sidestick |
| `cp`, `clap` | 39 | Clap |
| `lt`, `tom` | 41 | Low tom |
| `hh`, `hat` | 42 | Closed hi-hat |
| `ph`, `pedal` | 44 | Pedal hat |
| `mt` | 47 | Mid tom |
| `oh`, `ohh` | 46 | Open hat |
| `ht` | 50 | High tom |
| `cr`, `cymbal`, `crash` | 49 | Crash |
| `rd`, `ride` | 51 | Ride |
| `ch`, `china` | 52 | China cymbal |
| `tb`, `tambourine` | 54 | Tambourine |
| `sh`, `shaker`, `sk` | 70 | Shaker |
| `cb`, `cowbell` | 56 | Cowbell |

These aliases resolve for a `percussion` or inline `kit` target, where the
synth engine routes to the drum dispatch in
[`crates/neume-synth/src/drums.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-synth/src/drums.rs).
On pitched instruments the same names parse as identifiers, not drum aliases.

## Active-frame degrees

With `@scale :rast`, `^1` means Rast's tonic, `^3` means its third registered
degree, and `^8` means the tonic in the next period. The same mini pattern
means different pitch material under a different active frame:

```neume
@root 'C'
@scale :rast
@tuning :maqam_24edo

voice answer with synth :pluck = "^1 ^2 ^3 ^4 ^5 ^4 ^3 ^1"
```

Degree notation selects a coordinate in the active frame before tuning
maps it to a pitch. Use MIDI note numbers or scientific pitch names
to write absolute pitches.

## Pitched notes

```text
c4    -- middle C (MIDI 60)
c#4   -- C sharp 4 (MIDI 61); `cs4` is the same
db4   -- D flat 4 (MIDI 61)
c-1   -- MIDI 0
g9    -- MIDI 127 (high G)
```

The implementation at `mini.rs:resolve_token` parses head letter, optional accidental (`#`, `s`, `b`), and signed octave. The pitch is computed as $12 \times (\mathrm{octave} + 1) + \mathrm{letter\_offset} + \mathrm{accidental\_offset}$. Out-of-range pitches (negative, or above 127) are rejected.

## Subdivision rules

The bar is divided evenly among unweighted top-level tokens.

| Bar | Tokens | Each slot |
| --- | --- | --- |
| 1 | 4 | quarter (480 ticks at PPQ 480) |
| 1 | 8 | eighth (240 ticks) |
| 1 | 16 | sixteenth (120 ticks) |

A bracket subgroup `[a b]` further splits its parent slot. In
`"~ [c4 e4] ~ ~"`, the two notes share slot two as eighth notes.

A multiplier repeats a token within its assigned slot. In
`"c4*3 e4 g4 c5"`, the three Cs share the first quarter note. Elongation
changes the slot itself. In `"c4@2 e4 g4"`, the weights add to four,
so C takes two shares and E and G take one each. A weighted bracket
group such as `[c4 e4]@2` gets two shares as a group. Its contents then
divide those shares using their own weights.

## Pattern model

Neume materializes a mini-notation string into a `Pattern<MidiEvent>`
when it schedules the voice. Each event carries a start tick, duration,
pitch, velocity, and channel. The core's random-access query API is a
separate composition surface.

## See also

- [Reference: composition operators](./composition-operators.md) for `>>`, `||`, `|>`.
- [Reference: transform catalogue](./transforms.md) for transforms applied to mini-notation patterns.
- [Tutorial: your first track](../tutorials/02-first-track.md) for a worked example.
- Implementation: [`crates/neume-dsl/src/mini.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs).
