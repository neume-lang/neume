# neume-synth

`DefaultSynth` plays scheduled events using a patch per channel. It
preallocates subtractive, six-operator FM, wavetable, sample-playback,
and drum voices. Use `names` and `lookup` to browse the built-in patches.

From the repository root, render the fugue to a WAV and listen for
the different instruments as the voices come in.

```sh
cargo run --locked -p neume-cli -- play examples/book/fugue/04-complete-fugue.neu \
  --output /tmp/fugue.wav --seconds 30
```

The synth has channel-specific patches, tuning, and checked pitch-bend
ranges. For a note whose pitch moves during playback, see how the
runtime realizes continuous gestures against those ranges. The
workspace includes this synth in its applications and native SDK.
[Built-in playback](../../book/src/how-to/play-with-builtin-synth.md) ·
[Synth presets](../../book/src/reference/synth-presets.md) ·
[Continuous pitch gestures](../../book/src/reference/pitch-gestures.md)

[MIT license](../../LICENSE)
