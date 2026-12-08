# Python API

The Python extension uses the CLI's parser, standard package registry,
and scheduler. The example extracts a pattern from a schedule.
[Install the Python wheel](../how-to/install.md#install-the-python-wheel)

## Parse and schedule

`neume.parse(source)` takes Neume source text and returns a `Program`.
Give that program to `neume.schedule(program)` to get a `Schedule`. For
instance, run this from the checkout root with the extension installed.

```python
from pathlib import Path

import neume

source = Path("crates/neume-py/tests/fixtures/simple.neu").read_text()
program = neume.parse(source)
schedule = neume.schedule(program)
lead = schedule.voices["lead"]
print(schedule.bpm, schedule.ppq, [note.pitch for note in lead])
```

This fixture schedules two events with MIDI pitches 60 and 62. At 480
pulses per quarter note (`ppq`), a duration of 480 ticks is one quarter note. Parsing and scheduling can raise `ValueError` with a
diagnostic. The program is an opaque parsed value. Its representation reports
the statement count.

## Patterns and events

A *pattern* holds timed events. `neume.Event` is a named tuple with
`start_tick`, `duration_ticks`, `pitch`, `velocity`, and `channel`.
Channels are zero-based. `Pattern.from_events(events, name="")` accepts
these records, five-element tuples, or objects with the same fields. A
`Pattern` has `name` and `duration_ticks` properties and supports iteration
and `len(pattern)`. `events()` returns a NumPy structured array with the
five event fields. The tick fields are signed 64-bit integers and the
other fields are unsigned bytes.

| Operation | Result |
| --- | --- |
| `p \| q` | Merge two patterns on the same tick axis |
| `p >> ticks` | Shift the events in ticks |
| `p * (times, period_ticks)` or `p.repeat(times, period_ticks)` | Repeat with an explicit tick period |
| `p.transpose(semitones)` | Transpose event pitches |
| `p.strip(start_tick, end_tick)` | Keep the time slice selected by the Rust pattern operation |
| `p.map(callable)` | Call the function with each `Event` and collect returned events |
| `p.filter(callable)` | Keep events for which the callable returns a truthy value |

These operations return patterns. For example, you can keep `lead` and
compare it with `lead.transpose(12)`.

## Registered transforms

`neume.apply_transform(pattern, name, args, *, ppq=480, channel=None, seed=0)`
applies a transform from the [catalogue](transforms.md). Arguments can be
integers, floats, strings, lists, or tuples. A string beginning with `:`
becomes a symbol. If you omit the channel, Neume uses the first event's
channel, or channel 0 for an empty pattern. The seed gives stochastic
transforms a reproducible context.

For instance, `neume.apply_transform(lead, "transpose", [12])` produces
pitches 72 and 74 from the fixture above.

## Schedule inspection

| Property | What you can read |
| --- | --- |
| `bpm`, `ppq`, `voices` | Initial tempo, tick resolution, and a name-to-pattern mapping |
| `cues` | Materialized pattern bodies by cue name |
| `automations` | Scheduled continuous-controller plans by name |
| `package_registry_id`, `package_registry_revision`, `package_ids` | The frozen standard package snapshot used for scheduling |
| `trace` | Applied transforms and schema colimits in the shared application trace |
| `event_identities`, `provenance_identities` | Where materialized events came from, including the binding, segment, plan, and concrete identity |

An `AutomationPlan` has `curve`, `from`, `to`, `span_ticks`, `points`,
and `cc` properties. `points` contains the scheduled tick and value pairs.
Only cues with a materialized pattern contribute a value to `cues`.

## Export and render

`neume.export(pattern, path, format, *, bpm=120.0, ppq=480, track_name=None)`
writes one pattern. `neume.render(source, path, format=None)` writes the
scheduled voices of a `Program` or `Schedule`. If you omit the format from
`render`, its writer comes from the path suffix. Both accept MIDI
(`midi`, `mid`) and MusicXML (`musicxml`, `xml`, `mxl`). The Python
MusicXML writer emits XML for these spellings. Pass a `.musicxml` path when
you want the file extension to describe the contents.

```python
neume.export(lead, "lead.mid", "midi", bpm=schedule.bpm, ppq=schedule.ppq)
neume.render(schedule, "score.musicxml")
```

Use the [CLI output commands](cli.md#common-subcommand-surfaces) for audio,
stems, and the other notation writers. The [Python tests](https://github.com/neume-lang/neume/tree/main/crates/neume-py/tests)
check fixture pitches, structural provenance, and exported bytes.
