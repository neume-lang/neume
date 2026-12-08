# Give the series a register and rhythm

Give the classes `[0, 1]` pitches near middle C and put `[4, 6]` an
octave above the E and F sharp there. The leap helps the last two notes
sound like a group. Add `register_path`, `event_rhythm`,
`realization_plan`, and `ordered_midi` to the import.

```neume
registers = register_path([60, 61, 76, 78])
```

Using `64` and `66` for the last two references would put E and F sharp
closer to the first pair. To hear a difference in grouping that comes
from time, give the phrase a longer gap before the third note. The
onsets and durations below are in ticks.

```neume
timing = event_rhythm([0, 240, 720, 960], durations=[180, 180, 180, 360], velocities=[82, 72, 90, 72])
```

The plan brings together the partition, register references, and timing.
Here `form=:prime` with `parameter=0` plays the source as written. The
`ordered_midi` target gives us a pattern that a voice can play.

```neume
plan = realization_plan(source, source=source, form=:prime, parameter=0, partitions=[2, 2], registers=registers, timing=timing)
events = realize(plan, with=ordered_midi(), seed=101)
voice lead on synth = events
```

```sh
neume parse series.neu
neume play series.neu --output series.wav --seconds 2
```

Move the third onset to tick `480` and compare the two sounds. Is the
jump to E enough to hear a break even with the shorter pause? The
partition records where we intended the break. What you can hear comes
from the notes and timings we supplied.

For the inversion, use `inverted` as the first argument to the plan,
keep `source=source`, and set `form=:invert` and `parameter=3`. Give the
new classes `[3, 2, 11, 9]` register references. You can listen to the
inversion in the same rhythm or bring it in against the original as we
did with the answer in the fugue. The longer study overlaps four
forms of a twelve-position row.
[Four-note checkpoint](https://github.com/neume-lang/neume/blob/main/examples/book/serial/four-note-study.neu) ·
[Ordered Crossing Lines](https://github.com/neume-lang/neume/blob/main/examples/book/serial/ordered-crossing-lines.neu)
