# Feature availability

Check the host, device, or service requirements before connecting a
Neume score to another system.
[Feature map](feature-map.md)

## Installed and external capabilities

The CLI, TUI, Python package, and VS Code extension each have a distribution
target and version. Live audio and MIDI use the devices selected in your
profile. Install the CLAP or VST3 plugin on the host that will load it.
To try a score before configuring devices, render it to WAV.
[Release artifacts](release-artifacts.md) ·
[Audio profiles](audio-profiles.md) ·
[Plugin hosting](../how-to/host-plugins.md) ·
[Your first sound](../tutorials/01-first-sound.md)

The Max for Live example sends Live transport state to Neume over OSC.
The optional Link provider synchronizes tempo and phase and can share
audio with a compatible peer. Editing a Live Set through an
Ableton Extension requires a supported Extension build. Use the transport
guide to choose the interface for your version of Live.
[Live transport](../how-to/control-neume-from-ableton-live.md) ·
[Ableton Link](../how-to/sync-ableton-link.md)

The Pure Data vanilla example takes control messages and returns status.
SuperCollider can render an exported score or receive a live schedule
through a running SuperCollider session. Check each guide for the tested versions and setup.
[Pure Data](../how-to/use-pure-data.md) ·
[SuperCollider](../how-to/use-supercollider.md)

## Host, device, and sharing examples

Use the same two scores to compare Max, VCV Rack, JUCE, and DAW
interchange. The prepared preview includes a map between the events in
the host and the roles in the score. When a tool uses a fixed-pitch
projection, you can inspect its tuning error in the fixture.
[Host and device integrations](integration-contracts.md)

You can preview and verify a score revision offline, then exercise
publication and import on a disposable AT Protocol server. Service
adapters prepare cards, recordings, and listen records. Sending those
records to a live service needs a publishing account and the appropriate
authorization for that action. [Score sharing](score-sharing.md)

Controller workflows use MIDI ports and device profiles. The native
runtime also reads calibrated CV from DC-coupled audio interfaces.
Both inputs can drive a macro at the start of a bar. The Daisy and
Arduino examples are source builds under hardware evaluation.
[MIDI input](../how-to/route-midi-in.md) ·
[Device profiles](device-profiles.md) ·
[Daisy Seed](https://github.com/neume-lang/neume/issues/35) ·
[Arduino](https://github.com/neume-lang/neume/issues/36)

For a browser host, try the local workbench preview for source editing and
built-in synth loops. The runtime also includes an AudioWorklet example and
a project storage fixture.
[Browser runtime](browser-runtime.md)

## Performance and release verification

Installed-artifact checks run the same CLI, TUI, Python, and editor
builds that the release distributes. Live-stage tests exercise a
different path. They run for eight hours on real audio and MIDI
hardware with external peers. If you're evaluating a live setup, check
its audio profile, the behavior when a device disconnects, and how you
can stop playback or read critical status.
[Stage test guide](https://github.com/neume-lang/neume/tree/main/ops/stage-soak) ·
[Audio recovery](audio-profiles.md#recovery-after-a-stream-fault) ·
[Accessibility](accessibility.md) ·
[Release procedure](https://github.com/neume-lang/neume/blob/main/RELEASING.md)
