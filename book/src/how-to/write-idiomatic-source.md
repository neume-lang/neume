# Write idiomatic `.neu` source

Put each bar on its own line so you can find notes by position. Reuse
declarations and seeds where they express a musical relationship. Compare
the MIDI export or render before and after to check the rewrite.
[Declarations](../reference/declarations.md) · [Expressions](../reference/expressions.md)

For typed composition and live controls, start with a phrase in relative
degrees and give its entrances separate names. Prepare the versions you
want to play, then keep the device name, channel and controller numbers
in the route block. A knob or LFO can use the same named gesture.
[Worked language examples](worked-language-examples.md)

## Inspect before changing

Ask the linter what it can see before you edit the file.

```text
neume lint piece.neu
```

The linter can point to redundant syntax. Whether four voices are
parts of one registered role scheme is a musical decision you make
from their relationship. Keep calls such as `mode_walk` if they name
the operation you want to retain when you edit the material.

## Choose typed built-in targets

Use a named instrument when several voices share the same synth
settings. For instance, declare the pad once.

```neume
instrument pad = synth :warm_pad
```

A drum kit supplies the corresponding unpitched target.

```neume
percussion drums = kit :default
```

A device, plugin, or manually assigned channel needs an explicit
`bus`. For instance, this bus names an external MIDI port.

```neume
bus hardware : midi 'IAC Driver Bus 1'
```

If exactly one voice needs a built-in target and nothing routes or maps
parameters to it, inline it:

```neume
voice guide with synth :pluck = "c4 e4 g4 c5"
```

## Make bars visible

In a `pattern` block each string is a bar. So a line break of this
form is a change in time. Use one string for each whole bar.

```neume
voice phrase on lead = pattern [
  "c4 d4 e4 g4"
  "g4 f4 d4 c4"
]
```

## Name musical generators directly

Replace an empty source piped into a pattern-generating transform:

```neume
voice clave on drums = punctuation(:son_clave_3_2)
```

For a hand-authored phase set, prefer one-based positions over a Boolean
string:

```neume
voice guide on drums = hits([1, 5, 9, 13], pitch=:bd, velocity=88, steps=16)
```

Keep a Boolean `onsets` mask when you import the mask as data or pass it to
an algorithm that uses that representation.

## Use named arguments

Name numeric arguments whose positions are easy to confuse:

```neume
let dense = source |> laya(numerator=3, denominator=2)
voice pulse on drums = punctuation(:usul_aksak_9_8, strength=0.74)
```

Short, conventional transformations such as `swing(7, 16)` may remain
positional. The formatter does not rename arguments that have no stable
semantic name.

## Use the active frame

When a phrase is intentionally frame-relative, declare the frame and write
degrees:

```neume
@root 'C'
@scale :rast
@tuning :maqam_24edo

voice answer with synth :pluck = "^1 ^2 ^3 ^4 ^5 ^4 ^3 ^1"
```

Use scientific pitches or MIDI note numbers when a passage needs fixed
pitches.

If a pitched voice already uses the active frame, remove a trailing
`quantize` that merely repeats the same frame choice. Keep explicit
quantization where you convert absolute pitches or imported material to
the active frame.

## Consolidate complementary roles

Replace repeated role pipelines over one source:

```neume
voices from figure using roles :kotekan_polos_sangsih
  role :polos as polos_part on polos
  role :sangsih as sangsih_part on sangsih
```

Use this when the two parts are projections of `figure`. Neume
evaluates the figure once and applies the registered roles to that
result.

## Centralize reproducibility

Set one root seed:

```neume
@seed 19

voice walk on oud = mode_walk(:rast, steps=16, step=1)
```

Child operations derive stable streams from the root and their composition
paths. Keep a local `seed=` only when the independent stream is intentional.
Moving a stochastic expression can change its path-derived stream; pin it
locally when refactoring must preserve that exact sequence.

## Preview automatic fixes

Print safe rewrites without touching the file:

```text
neume lint --fix piece.neu
```

If the result is correct, apply it:

```text
neume lint --fix --write piece.neu
neume fmt --write piece.neu
```

Then parse and lower the new source. The expansion lets you check
the buses and generated role voices against the original routing.

```text
neume parse piece.neu
neume expand piece.neu
```

Keep editing the concise source. Use the expansion as a comparison
when a generated voice is routed somewhere you didn't expect.

## Verify behavior

Run the same export or render you use for the composition and compare:

```text
neume export -i piece.neu -o /tmp/piece.mid -f midi
```

Compare the length, note events, and tuning with your earlier export.
If the rewrite moves a seeded expression, an onset or pitch difference
may be coming from its new location. If the score uses a named role or
punctuation, check that its name still appears at the point where you
produce those events.
[Why the concise forms lower this way](../explanation/ergonomic-surface.md)
