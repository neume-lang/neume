# neume-output

The format writers take events that have already been scheduled. Use
`write_multi_voice_midi` to give each voice a named track alongside a
conductor track. Use `write_multi_voice_musicxml` when you need one
notated part per voice with measures drawn from the source meter. There
are also a Reaper project writer, single-track MIDI, and control-pattern
types for downstream applications.

From a checkout, export a score and open the result in a MIDI sequencer.

```sh
cargo run --locked -p neume-cli -- export \
  -i examples/modal_dorian.neu -o /tmp/modal.mid -f midi
```

If a voice carries pitch gestures, the ordinary MIDI writer can set
Pitch Bend Sensitivity with an RPN and keep the bend within its channel.
The `mpe` feature is on by default. Its Type 0 writer assigns member
channels to give notes independent bends and reports the chosen
realization. The CLI combines all voices into this track when an MPE
export selects no single voice.

The MusicXML writer preserves notes and measures. The Reaper writer
places notes in MIDI items. Use `neume-foreign` to export LilyPond.
See the format reference for details each writer can preserve.
[File formats and export limits](../../book/src/reference/file-formats.md) ·
[Render to files](../../book/src/how-to/render-to-files.md) ·
[Pitch gesture options](../../book/src/reference/pitch-gestures.md)

[MIT license](../../LICENSE)
