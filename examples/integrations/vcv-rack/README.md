# Play Neume roles in VCV Rack

Give each Neume part a row in Rack. For *Cycle Flower*, put the two
complementary roles in the first two rows, then the gong and midpoint
marker. The stock modules read a MIDI export. The optional Score CV
module reads the prepared preview directly.

## Open the stock patches

Make the two MIDI files with Neume.

```sh
neume export -i examples/book/cyclic-interlocking/cycle-flower.neu \
  -o /tmp/cycle-flower.mid -f midi
neume export -i examples/book/hindustani/04-yaman-in-teental.neu \
  -o /tmp/yaman-in-teental.mid -f midi
```

Make a virtual MIDI input called **Neume Rack**. On macOS
you can use an IAC bus in Audio MIDI Setup. Open the patch
for either score in Rack Free 2.6.6. Choose the input on each
MIDI-CV module and your audio device in the Audio module.
Send the file from a sequencer so the sequencer controls tempo
and transport.
[Cycle Flower](cycle-flower.vcv) · [Yaman in Teental](yaman-in-teental.vcv)

| Score | MIDI channels, counted from 1 |
| --- | --- |
| Cycle Flower | `polos` 1, `sangsih` 3, cycle gong 5, midpoint 6 |
| Yaman in Teental | `gat` 1, `tonal_center` 3, `theka` 10 |

Note that the Yaman file uses channel 1 for both tonal tracks.
Set `tonal_center` to channel 3 in the file player before you
try to follow the rows. Velocity controls the mixer CV and
note gates open each voice's VCA. The patches use fixed 12-EDO
pitches with pitch bend disabled. The original tuning and synth
automation are in the source and shared manifest.
[Rack core modules](https://vcvrack.com/manual/Core) ·
[Shared previews](../shared/README.md)

## Build Score CV

This build uses CMake 3.22 or newer, the Rack 2.6.6 SDK, and the
Neume static library. The following command was checked on
macOS arm64.
[Rack SDK archive](https://vcvrack.com/downloads/)

```sh
cargo build --locked -p neume-sdk
cmake -S examples/integrations/vcv-rack -B /tmp/neume-rack-build \
  -DCMAKE_BUILD_TYPE=Release \
  -DNEUME_RACK_SDK=/path/to/Rack-SDK \
  -DNEUME_SDK_LIBRARY="$PWD/target/debug/libneume_sdk.a"
cmake --build /tmp/neume-rack-build --config Release
ctest --test-dir /tmp/neume-rack-build -C Release --output-on-failure
```

Copy the build's whole `Neume` plugin directory to Rack's
plugin directory for that architecture. Add **Score CV** and
right-click to choose a score. At 44.1 or 48 kHz you should
hear two seconds once the new selection takes effect. Send a
positive edge to **Reset** to hear it again. When you're
comparing onsets, allow for the one sample of delay in a Rack
patch cable.

Connect **Pitch**, **Gate**, and **Velocity** to polyphonic
inputs. Each role shows its latest held note on one channel.
Pitch is `(MIDI key - 60) / 12` V. Gates are 0 or 10 V, and
velocity scales from 0 to 10 V. Every gate closes at the end.
For Yaman, the channels are `gat`, `theka`, `tonal_center`.
This preview uses the fixed-pitch profile, whose tuning loss
is recorded in the manifest. Save the patch and reopen it
to get back to the same preview selection.

## Reproduce the checks

CTest checks pitch, gates, event order, reset, and final
releases for both scores at both rates. To check the installed
Rack engine, use the host probe. It loads the stock patches
and optional module, injects MIDI through Rack's driver, and
reads the module voltages. On macOS arm64, compile it against
the pinned SDK and link the host library.
[Host probe source](host_probe.cpp)

```sh
rack_sdk=/path/to/Rack-SDK
rack_resources='/path/to/VCV Rack 2 Free.app/Contents/Resources'
rack_probe_dir=$(mktemp -d)
mkdir -p "$rack_probe_dir/user/plugins-mac-arm64"
cp -R /tmp/neume-rack-build/Neume "$rack_probe_dir/user/plugins-mac-arm64/"
c++ -std=c++17 -I "$rack_sdk/include" -I "$rack_sdk/dep/include" \
  examples/integrations/vcv-rack/host_probe.cpp "$rack_resources/libRack.dylib" \
  -o "$rack_probe_dir/rack-probe"
DYLD_LIBRARY_PATH="$rack_resources" "$rack_probe_dir/rack-probe" \
  "$rack_resources" "$rack_probe_dir/user" "$PWD/examples/integrations/vcv-rack"
```

The probe checks native CV onset and Rack's saved patch
state. To measure actual audio driver behavior, MIDI jitter,
or CV calibration, put the measuring device at the physical
output you'll use.
[Rack plugin licensing](https://vcvrack.com/manual/PluginLicensing)
