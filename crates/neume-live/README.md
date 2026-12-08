# neume-live

A Neume arrangement places events on a timeline. A live `Session` lets you
launch those events as clips and scenes, set launch quantization, and change
track levels while playback continues. This crate owns the session, including
track and group routing, sends, automation, undo, and snapshots of mixer and
plugin state. Start with `Session` and `LiveRuntime` if you're connecting
an application to a prepared session.

To hear the mixer and check what one of its taps captures, render the same
session to the master and to stems. From the repository root, run the following.

```sh
cargo run --locked -p neume-cli -- play examples/golden/synth_groups.neu \
  --output /tmp/neume-master.wav --stems /tmp/neume-stems
```

The stem tap and master render run in the same mixer traversal and share
sample positions. Nonlinear effects can affect how the files recombine.
[Stem stages and recombination](../../book/src/reference/offline-stems.md)

A `Project` snapshot can retain bounded CLAP and VST3 state and check the
plugin's identity when it restores that state. A `PerformanceLog` records
accepted and rejected commands, source revisions, and the actual audio boundary
where a revision took effect. Sparse changes retain the cut or crossfade plan.
A full reload retains the prepared replacement session and its tempo
projection. The audio callback publishes fixed-size receipts and the
control side saves the log. [Save and load a project](../../book/src/how-to/save-load-project.md)

The runtime exposes authorized OSC controls and uses the mixer owners to
resolve profile-declared outputs and captures. A device fault stops and
silences playback. The CLI and TUI reopen automatically when the same
persistent device and exact configuration return. A same-shape configuration
change needs a separate application decision. The recovery report gives you
the retained state and the resulting gap.
[OSC control](../../book/src/reference/osc-control-input.md) ·
[Audio profiles and recovery](../../book/src/reference/audio-profiles.md)

The CLI and TUI carry this crate in their builds. Use the repository to
work on the Rust session API.
[Arrangement and session playback](../../book/src/explanation/arrangement-vs-session.md) ·
[Session and runtime API](src/lib.rs)

[MIT license](../../LICENSE)
