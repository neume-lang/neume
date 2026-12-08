# Arrange a phrase with typed choices

Write the motif once and give the lead and bass different ways to call
for it. The lead plays the tonic and second degree in the written
frame, answers a fifth above them, then plays a pickup. The bass begins
from the same motif one octave below.

```neume
{{#include ../../../examples/small/structure/phrase_choices.neu}}
```

`raise_by(7)` returns a function that keeps the seven-semitone interval.
`answer_with` takes that function in a settings record. Its `let`
binds the motif and the function by field name. The open row lets the
call also supply a rehearsal label. `play_pair` unpacks an ordered pair
and plays the call before the answer.

`choose` handles `:straight` and `:lift(interval)`. The bass passes
`:drop(12)`, a case supplied by the caller. The catch-all passes that
value to `bass_take`, which reads its interval. Use `variant :drop(7)`
to bring the bass up a fourth, or `variant :straight` to put the
bass on the motif itself. The lead's
interval comes from `raise_by(7)` in the settings record. Change it to
`raise_by(5)` to hear the answer a fourth above the call.

From the repository root, check the definitions and render the score.

```console
neume check --types examples/small/structure/phrase_choices.neu
neume play examples/small/structure/phrase_choices.neu --output phrases.wav --seconds 10
```

[Typed definitions](../reference/typed-definitions.md) · [Edit and launch a track in the TUI](../tutorials/05-tui-tour.md)
