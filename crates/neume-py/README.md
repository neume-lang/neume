# neume-py

Use the `neume` wheel to parse and schedule scores in Python. Match the
wheel version to your other Neume tools. This example creates an
environment for version `0.1.0`.

```sh
python -m venv .venv
source .venv/bin/activate
python -m pip install --pre "neume==0.1.0"
```

Try parsing two notes, check their pitches in the schedule, and give
that schedule to the MIDI writer.

```python
import neume

program = neume.parse('voice lead on synth = "60 62"')
schedule = neume.schedule(program)
assert [event.pitch for event in schedule.voices["lead"]] == [60, 62]
neume.render(schedule, "lead.mid")
```

You can also pass the parsed program to `render`. Both calls run
declared compile or export hooks. `schedule.trace` and
`schedule.event_identities` let you relate the output events to the
structural realization. `schedule.package_ids` names the packages
from the same frozen standard registry used by the CLI.

The wheel uses Python's stable ABI with Python 3.10 as its minimum.
Neume distributes wheels for Linux x86-64, macOS universal2, and
Windows x86-64. To work on the native bindings, install Maturin into
an active environment and build from the checkout.

```sh
python -m pip install "maturin>=1.8,<2" "pytest>=8,<10" numpy
maturin develop -m crates/neume-py/Cargo.toml
python -m pytest crates/neume-py/tests
```

`neume-py` is the workspace crate behind the Python distribution.
It uses the format-only MIDI and MusicXML writers so you can run these
workflows without starting a native audio session.
[Install Neume](../../book/src/how-to/install.md) · [Python integration tests](tests)

[MIT license](../../LICENSE)
