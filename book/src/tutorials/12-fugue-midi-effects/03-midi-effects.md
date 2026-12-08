# Change the notes' velocity and timing

Accent the first beat of each bar without moving the notes. Copy your
score, set `@bars` to `8`, and replace the voices with one that plays
the subject twice.

```neume
let accented = subject |> accent([8, -3, 2, -2], 480, 0.65)
voice test_phrase on synth = subject >> accented
```

The four values give velocity adjustments at grid positions 480 ticks
apart. The opening A gets the first adjustment (`8`), and the next bar's
opening E gets it again. Set the last argument to `0` if you want to hear
both halves without the velocity changes. Render for 21 seconds as we did
for the subject and answer.

The next version shifts onsets by ticks. In `(1, 2)`, `1` selects the
grid position and `2` delays a note there by two ticks.

```neume
let shifted = subject |> push_pull([(0, -3), (1, 2), (2, -2), (3, 2)], 480)
voice test_phrase on synth = subject >> shifted
```

At 92 BPM, two ticks amount to about 2.7 milliseconds, which you may have
trouble hearing in this phrase on its own. Try increasing the positive
shift in `(1, 2)` to `24` and following the second beat of each bar.

I put the original phrase before a series of edits in the linked example,
so you can compare each one with the opening. `grace` is the one to listen
for if you want to hear an actual note added before an existing attack.
[Effect gallery source](https://github.com/neume-lang/neume/blob/main/examples/book/fugue/03-midi-effects-gallery.neu) ·
[Transform catalogue](../../reference/transforms.md) ·
[Add an episode and a cadence](04-complete-fugue.md)
