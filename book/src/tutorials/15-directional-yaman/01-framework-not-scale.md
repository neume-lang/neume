# Establish Sa

Take middle C as Sa. The package calls a pitch with a named role in the
melodic framework a *pole*. Sa is the pitch the phrase establishes and
can return to.

The package writes a melodic position as a degree and a register offset.
Let's give Sa degree zero in the middle register.

```neume
use org.neume.theory.directional_modal exposing [pedagogical_yaman, position]

framework = pedagogical_yaman()
sa = position(0, register=0)
```

The first file plays MIDI 60 directly. Listen to it as your reference
pitch.

```sh
neume play examples/book/directional-yaman/01-establish-sa.neu \
  --output yaman-sa.wav --seconds 3
```

**Question.** If you change `sa` to `position(0, register=1)` here, what
changes in the WAV?

**Answer.** You still hear MIDI 60 because the voice plays the literal
note. The position is one period higher in the framework. We'll connect
the position to the voice through a route on the next page.

[Next, dwell on Ga](02-route-and-gesture.md)
