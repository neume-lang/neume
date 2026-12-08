# Retune one partial

Hold the lower wave at 110 Hz and move the upper one from 165 Hz to 176
Hz. A *retuning point* gives the list of frequency ratios at a
particular tick. Use `1/1` for the lower wave in both lists to hold it
at the reference frequency.

Add `retuning_point`, `retuning_trajectory`, `realization_plan`, and
`with_retuning` to the `exposing` list. Then attach the two points to the
plan.

```neume
origin = retuning_point([ratio(1, over=1), ratio(3, over=2)], tick=0)
turn = retuning_point([ratio(1, over=1), ratio(8, over=5)], tick=960)
breath = retuning_trajectory([origin, turn])

base = realization_plan(spectrum, reference_midi=45)
shaped = base |> with_retuning(trajectory=breath)
```

```sh
neume expand examples/book/spectral/02-retune-one-partial.neu
```

At 480 ticks per quarter note and 60 BPM, the second point is two seconds
in. The calculation for the upper partial is `110 × 8/5 = 176`. You
can read the list for `turn` in index order because we made `root` index
1 and `upper` index 2. A third ratio would require a third partial.

A target with fixed MIDI note numbers can approximate the opening
frequencies. The next lesson shows how to select that target.
[Next, choose a playback target](03-target-realization.md)
