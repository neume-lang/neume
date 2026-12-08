# Check the macOS MIDI handoff

Check how AudioToolbox reads the exported MIDI files. The probe counts
note pairs and tracks, tests the initial tempo and beat-to-seconds
conversion, and reports bends and the last note release. Run it from
the repository root with the Xcode command-line tools.

```sh
probe_dir=$(mktemp -d)
python3 examples/integrations/daw/prepare.py --neume neume "$probe_dir/handoff"
clang -std=c11 -Wall -Wextra -Werror -framework AudioToolbox -framework CoreFoundation \
  examples/integrations/daw/macos/decode.c -o "$probe_dir/decode"
"$probe_dir/decode" \
  "$probe_dir/handoff/cycle-flower/score.mid" \
  "$probe_dir/handoff/cycle-flower/score.mpe.mid" \
  "$probe_dir/handoff/yaman-in-teental/score.mid" \
  "$probe_dir/handoff/yaman-in-teental/score.mpe.mid"
```

On macOS 15.6.1, both Cycle Flower files decoded to 168 notes
at 96 BPM. The ordinary file had four source channels on one
track. The MPE file carried 336 pitch bends. Yaman's Type 1 file
had a conductor track and three tracks with 62, 16, and 16
notes. The Type 0 MPE file had all 94 notes on one track and
177 pitch bends. Both readings were within 0.001 BPM of the
authored 86.

## Capture a live clock

To check the running clock, give Neume a temporary CoreMIDI destination
and timestamp the messages as they arrive. The probe plays Cycle Flower
with a 120 BPM override. It checks for Start, at least 96 clock
pulses, and Stop, with a mean tempo within 1 BPM of 120.

Use a working Neume audio profile as the final argument. A silent
loopback device is enough when you're checking the MIDI clock
without listening to the audio.

```sh
clang -std=c11 -fblocks -Wall -Wextra -Werror -framework CoreMIDI -framework CoreFoundation \
  examples/integrations/daw/macos/clock.c -o "$probe_dir/clock"
"$probe_dir/clock" neume examples/book/cyclic-interlocking/cycle-flower.neu /path/to/profile.toml
```

With BlackHole 2ch on Apple Silicon at 48 kHz, 32-bit float, and
a 256-frame block, the probe captured Start, 106 pulses, and Stop.
It measured 120.050 BPM. At 120 BPM, the ideal interval between
MIDI clocks is 20.833 ms. The 95th percentile interval error was
4.836 ms and the maximum was 4.905 ms in that run. The timestamps
are arrival times at the virtual MIDI destination. To compare a
hardware connection or Link peers, take the measurement where
the receiving device observes the clock.
