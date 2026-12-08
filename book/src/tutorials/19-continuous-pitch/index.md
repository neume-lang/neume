# Build one continuous glide and realize it three ways

Hold middle C for two bars, then compare it with a version that bends
continuously to C sharp. Start with the file that plays MIDI 60 on its
own.

```sh
neume play examples/book/pitch-gesture/01-steady-note.neu \
  --output steady-note.wav --seconds 7
```

## Add a pitch curve

A *pitch gesture* moves from the pitch the voice is already playing. A
`:meend` with a depth of one degree bends C to C sharp in `12tet`.
Replace the voice declaration and keep its bus and section.

```neume
voice continuous_glide on lead = "60" |> ornament(:meend, depth=1)
```

```sh
neume play examples/book/pitch-gesture/continuous-glide.neu \
  --output continuous-glide.wav --seconds 7
```

Play the steady note and then the glide. Where in the glide do you
hear the pitch moving fastest? The curve starts and ends with a slope
of zero, so the change should be easier to hear near the middle.

## Export the same note

For MIDI, we have to express the change using a *pitch bend* message,
whose values are relative to a channel's configured range. The same
one-semitone bend uses half that range when the receiver is set to
bend up two semitones. You can export both ordinary MIDI and MIDI
Polyphonic Expression (MPE) from the curve we just wrote.

```sh
neume export -i examples/book/pitch-gesture/continuous-glide.neu \
  -o continuous-glide.mid -f midi
neume export -i examples/book/pitch-gesture/continuous-glide.neu \
  -o continuous-glide-mpe.mid -f mpe
```

Ordinary MIDI bends every sounding note on the channel. MPE can put the
gliding note on a member channel of its own to keep other notes steady.
Either export plays this isolated glide when the receiving synth is
configured for its messages.

To follow what Neume sends in each case, read the focused test. It
checks the built-in synth, MIDI with an isolated channel, and MPE
allocation using the same curve. It also checks the error you get
if the gesture asks for a bend beyond the configured range.

```sh
cargo test -p neume-book-tests --test pitch_gesture_tutorial
```

[Complete glide source](https://github.com/neume-lang/neume/blob/main/examples/book/pitch-gesture/continuous-glide.neu) ·
[Pitch gesture reference](../../reference/pitch-gestures.md) ·
[Next, retune two components in the spectral tutorial](../14-spectral/index.md)
