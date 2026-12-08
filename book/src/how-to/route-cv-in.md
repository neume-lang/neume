# Choose a reply with CV or MIDI

In [Downbeat Reply](https://github.com/neume-lang/neume/blob/main/examples/small/performance/downbeat_reply.neu),
a low LFO selects the plain Rast reply. A high LFO raises the contour by two
degrees, moves the landing from pulse six to pulse eight, and turns up the
echo. The score builds both one-bar replies from the same phrase with one
lens for the degrees and another for rhythmic placement.

## Patch the ES-9

1. Send a slow LFO to IN 5. Set **Input DC Blocking** for IN 4/5 to off
   in the ES-9 configuration tool. That switch applies to both jacks.
   With the factory USB routing, IN 5 appears on host input channel 5.
   [ES-9 manual](https://www.expert-sleepers.co.uk/downloads/manuals/es9_user_manual_1.3.pdf#page=9)
2. Run `neume play --list-devices --json` and create a
   [duplex audio profile](configure-duplex-audio.md) using the catalog's
   persistent device ID and a supported configuration that includes
   input channel 5. Use `shared_device` when both streams use the ES-9
   at the same rate. Use `independent_bounded` when listening through
   another interface.
3. Open the score in the TUI and run `:audio-profile status` to confirm
   the input device and channel count. Press F2 for the Improv grid and
   F5 to start. After the two written bars pass, watch **Plain** and
   **Tuck** launch on downbeats as the LFO moves.

```console
neume-tui examples/small/performance/downbeat_reply.neu --audio-profile es9.toml
```

```neume
route audio -> macro answer where
    cv 5 from -0.1 to 0.1 -> :reply on downbeat
    phrase -> scene ['Plain', 'Tuck']
    wet -> echoes.'mix'
```

### Calibrate the range

Start with the example's −0.1 to +0.1 for an approximately ±1 V LFO on
the ES-9. `from` and `to` take normalized input readings on the −1 to 1
scale. Hold the source at the low end of the range you want to play and
run `:macros`. Copy the displayed **input** level. Repeat at the high end,
put the two readings in the `cv` line, and reload with Alt-r. Run
`:macros` again. Its **gesture** value should read 0 at the first point
and 127 at the second. Alt-l opens the log if the reading has scrolled
off the status bar. With a free-running LFO, run the command at different
points in its cycle and use the lowest and highest readings you see.

On another DC-coupled interface, use the host input channel from its
routing and measure that channel's endpoints. For example, if channel 2
reads 0.25 at the low end of a unipolar source and 0.75 at the high end,
write `cv 2 from 0.25 to 0.75 -> :reply on downbeat`. A reading of 0.5
maps to 64. Values past the endpoints clamp at 0 and 127. Swap the
endpoints to reverse the gesture. Match the source voltage range to
the input's specification. A CV-to-MIDI converter can feed the MIDI
route below when the audio interface uses AC-coupled inputs.
[Expert Sleepers CVM-8](https://www.expert-sleepers.co.uk/cvm8.html)

## Use a MIDI knob

Uncomment the MIDI patch at the bottom of the score and remove the
CV route. Set the quoted port to the name reported by
`neume midi list-inputs`. Assign the knob to CC 22. A DAW can send
the same messages through a virtual MIDI port.
[Connect a controller or virtual port](route-midi-in.md#list-available-input-ports)

```neume
input knob : midi 'IAC Driver Bus 1'
route knob -> macro answer where
    cc 22 -> :reply on downbeat
    phrase -> scene ['Plain', 'Tuck']
    wet -> echoes.'mix'
```

Send 25, 100, 64, and 25, one per bar. The first value selects Plain.
The second selects Tuck. The middle value holds Tuck for another bar
and the last value restores Plain. With an LFO, listen for the same
choices as it crosses the two thresholds. The scene and echo setting
take effect together at the start of the next bar. With MIDI, the last
received value can repeat the phrase at each downbeat. A CV binding
takes the latest reading at the bar start when capture has delivered
new samples.

### Hear the two replies offline

```console
neume check examples/small/performance/downbeat_reply.neu --types --json
neume play examples/small/performance/downbeat_reply.neu --output downbeat-reply.wav --seconds 6
```

The check reports the contour and timing lens laws. The WAV plays Plain
followed by Tuck with the authored echo setting. Listen for the final
attack arriving two pulses later. Use the live patch to hear what happens
when the gesture chooses a reply at each downbeat.
[Typed macro reference](../reference/declarations.md#typed-performance-macros)
