# Listen to a Neume preview in JUCE

The same JUCE processor plays prepared Neume schedules in the standalone
app and the DAW. It passes sample positions and stereo buffers to the
Neume SDK. Select *Cycle Flower* to hear the cycle roles or *Yaman in
Teental* to hear a tuning and a changing synth parameter. The processor
embeds both scores and saves the chosen one in its state.
[Shared scores and previews](../shared/README.md)

## Build and run

Use CMake 3.22 or later and JUCE 9.0.6, commit
`654bdbc7a9db0dae90849b44abe91f339e9f0768`. Set the location
of that checkout and the Neume SDK library. Use `neume_sdk.lib`
for the archive path on Windows.
[JUCE 9.0.6](https://github.com/juce-framework/JUCE/releases/tag/9.0.6)

```sh
cargo build --locked -p neume-sdk
cmake -S examples/integrations/juce -B /tmp/neume-juce-build \
  -DCMAKE_BUILD_TYPE=Release \
  -DNEUME_JUCE=/path/to/JUCE \
  -DNEUME_SDK_LIBRARY="$PWD/target/debug/libneume_sdk.a"
cmake --build /tmp/neume-juce-build --config Release
ctest --test-dir /tmp/neume-juce-build -C Release --output-on-failure
```

Find the standalone app and VST3 bundle in
`NeumePreview_artefacts`. Run **Neume Preview** at 44.1 or 48
kHz, then click a score in its window. The processor plays
two seconds from frame zero and stops there. Save and reopen
the processor state to check the fixture selection.

The processor reads the host clock one block at a time. It
accepts stereo output, uses no input bus, and prepares up to
2,048 frames per block. An empty block leaves the cursor in
place. A larger block returns silence, with the same cursor
for the next valid block. Resources are prepared and freed
off the callback.

## Evidence and scope

On macOS arm64, CTest rendered both excerpts at both sample
rates with changing block sizes. The output matched direct
SDK samples within `1e-6`. The tests also checked empty and
oversized blocks, the saved selection, and Yaman's tuning and
automation. Neume instantiated the VST3 as
`ABCDEF01-9182-FAEB-4E65-756D4E765072` and rendered 96,000
frames through it at 48 kHz.

The processor supplies a fixture picker and its own frame
cursor. Keep source editing, MIDI routing, transport sync,
and host parameter automation in the host or Neume session.
To check a particular host, save a selected score, reload
it, and compare its bounced preview.
[JUCE license](https://github.com/juce-framework/JUCE/blob/9.0.6/LICENSE.md)
