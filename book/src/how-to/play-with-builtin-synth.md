# Play through the built-in synth

For live playback, give Neume an *audio profile* that identifies the
output device and its stream settings. The commands below use
`studio.toml` and the first tutorial's `hello.neu`.

## Create a profile from the device catalog

From the checkout, copy the example profile. Then ask the installed CLI
for the devices this machine can see.

```console
cp examples/audio/studio.example.toml studio.toml
neume play --list-devices --json
```

Copy `backend` and `backend_device_id` from the output descriptor. Choose
a format, channel count, sample rate, and buffer size that the device lists
as supported.
[Audio profile fields](../reference/audio-profiles.md)

```console
neume play hello.neu --audio-profile studio.toml --verbose
```

You should hear the kick on the selected output. `--verbose` puts
startup and fault status on separate lines so you can read the selected
configuration after the stream opens. Stop with Ctrl-C.

If a project supplies the selection, pass the specification and its
lock to `play`. These files can select physical audio. A saved mixer
snapshot passed with `--project` restores runtime settings.
[Project specification and lock](../reference/project-specification.md) ·
[Save and load a runtime project](save-load-project.md)

```console
neume play hello.neu --project-specification piece.neume-spec.toml --project-lock piece.neume-lock.json
```

## Override selected fields for one invocation

Use these options to request stereo output at 96 kHz with a 512-frame
buffer for one run. The device must support that configuration.

```console
neume play hello.neu --audio-profile studio.toml \
  --audio-rate 96000 --audio-buffer 512 --audio-channels 2 \
  --audio-role 0=left --audio-role 1=right
```

For a duplex profile, the corresponding `--audio-input-*` flags
choose input fields. Use `--audio-input` or `--no-audio-input` to
switch the input stream on or off. If a configuration is unavailable,
the profile's explicit fallback policy determines whether a fallback
can be used. [Configure duplex audio](configure-duplex-audio.md)

## Override the tempo

```console
neume play hello.neu --audio-profile studio.toml --bpm 100
```

The startup tempo for this run is 100 BPM, whatever the file's
`@bpm` says. The source file keeps its original tempo.

## Force looping or one-shot

A session with `loop` declarations continues by default. Pass
`--no-loop` to audition it once. For a piece arranged with
`section` declarations, pass `--loop` to hear two passes.
[Arrangement and session](../explanation/arrangement-vs-session.md)

## Launch a specific scene

Use `--scene main` to launch a scene named `main` at startup. Substitute a
scene from your score or from the TUI tutorial. [TUI scene example](../tutorials/05-tui-tour.md)

```console
neume play FILE.neu --audio-profile studio.toml --scene main
```

## Render to WAV instead of audio

If all you need is an audio file, give Neume a duration and an output
path. This render works without opening the device.

```console
neume play hello.neu --output /tmp/hello.wav --seconds 4
```

## Disable the built-in synth

Add `--no-synth` if you want an external instrument to produce the
sound. For instance, route one voice to a MIDI port and play the
score with the synth disabled. [MIDI output guide](route-midi-out.md)

## Respond to a device fault

A stream fault stops transport and silences held notes. If you
unplugged the device, watch the status after reconnecting it.

| Status | What to do |
| --- | --- |
| `device_absent` | Wait for the device named in the profile. |
| `configuration_changed` | Restart with a profile that matches the current stream configuration. |
| `exact_reopen_ready` | Wait for the recovery result. Neume found the same device and stream configuration. |
| `recovered` | Check the reported gap and restart playback when you're ready. |

[Audio fault recovery](../reference/audio-profiles.md#recovery-after-a-stream-fault) ·
[Built-in presets](../reference/synth-presets.md) ·
[CLI options](../reference/cli.md)
