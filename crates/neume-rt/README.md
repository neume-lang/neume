# neume-rt

`neume-rt` connects the portable engine to native devices and plugin
hosts. An application gives `Engine` a prepared event source and the
runtime dispatches audio and MIDI with sample positions inside each
block. Neume normally reaches it through `neume-live`, which owns the
session and mixer.

The engine integration tests show how to feed prepared events to a
native host and check its output.
[Engine integration tests](tests/engine_integration.rs) ·
[Portable engine](../neume-engine/README.md)

Audio output and capture can share a clock or use separate devices
with bounded input adaptation. The runtime can measure drift and
latency. On a callback fault, the control-thread recovery coordinator
probes for the same device and configuration, drains stale data, and
reports the gap after restart. The application decides whether to
approve a changed configuration.
[Audio clock domains](../../book/src/explanation/audio-clock-domains.md) ·
[Audio profiles](../../book/src/reference/audio-profiles.md)

CLAP and VST3 hosts provide discovery, parameter and MIDI routing,
bounded opaque state, and native plugin windows. On macOS, set
`NEUME_TEST_CLAP_PATH` to an installed plugin's bundle path and
`NEUME_TEST_CLAP_PLUGIN_ID` to its identifier to check its editor
without showing a window.

```sh
cargo run --locked -p neume-rt --example clap_gui_preflight
```

The runtime builds with Neume's native applications. It keeps source
parsing, realization, plugin loading, and file I/O on the control side
so the audio callback can work with bounded data. OSC uses separate
workers, and you can supply a Link clock through the optional
provider workflow.
[Scheduling and real-time safety](../../book/src/explanation/scheduling-and-rt-safety.md) ·
[OSC control input](../../book/src/reference/osc-control-input.md) ·
[Link provider](../../book/src/how-to/sync-ableton-link.md)

[MIT license](../../LICENSE)
