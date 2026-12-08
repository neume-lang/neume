# neume-serial

Reversing [0, 1, 4, 2] preserves membership in the `PitchClassSet`
and changes the positions in the `OrderedSeries`. Apply retrograde to
the series to retain the relationship between source and result positions. The package also supplies
transposition, inversion, multiplication, partitions, and an explicit EDO.

The four-note score shows how the choices separate in Neume
source. We reverse the series, then supply its register and rhythm.

```neume
use org.neume.theory.pitch_class_set_serial exposing [ordered_series, series_retrograde, register_path, event_rhythm, realization_plan, ordered_midi]
source = ordered_series([0, 1, 4, 2])
row = source |> series_retrograde()
register_target = register_path([60, 64, 67, 72])
timing_target = event_rhythm([0, 240, 600, 960], durations=[180, 300, 180, 420], velocities=[84, 70, 90, 76])
plan = realization_plan(row, source=source, form=:retrograde, parameter=0, partitions=[2, 2], registers=register_target, timing=timing_target)
events = realize(plan, with=ordered_midi(), seed=23)
```

The events keep their relation to the source row, the form that
derived them, and their partitions and positions. The standard
application includes this package. Its implementation, including
the set-class analysis and checked group actions, lives in the
workspace.
[Serial tutorial](../../book/src/tutorials/13-serial/index.md) ·
[Serial package tests](tests/serial_package.rs) ·
[Structural system](../../book/src/reference/structural-system.md)

[MIT license](../../LICENSE)
