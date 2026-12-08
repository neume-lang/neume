# Check the movement

The two movements produce four fixed MIDI notes. Their realization uses
`base_midi=60` for the reference pitch and `step_ticks=360` to give each
position the same duration.

```neume
plan = opening |> target_fixed_midi(framework=framework, base_midi=60, step_ticks=360, velocity=82, gesture_policy=:discrete_positions)
notes = realize(plan, with=fixed_midi(), seed=1506)
voice yaman on melody = notes
```

```sh
neume inspect source-provenance examples/book/directional-yaman/02-dwell-on-ga.neu \
  --binding notes --detail expanded
```

Find `dwell.Ga` and `discrete_positions` in the report. The first is the
label we chose for the turn. The second tells us how this target plays a
movement, as a sequence of fixed pitches.

Now copy the file and change `[ga, ma, ga]` to `[ga, ma]`. Run the same
inspection on the copy. The first error should include
`modal.pole.not_reached`. The line now ends at Ma. A dwell about Ga
requires the movement to reach Ga again, so describe the shortened
line with a different movement kind.

[Previous, dwell on Ga](02-route-and-gesture.md) ·
[Next, extend and render the phrase](04-render-and-listen.md)
