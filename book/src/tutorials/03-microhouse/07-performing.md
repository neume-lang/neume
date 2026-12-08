# 7. Play and export the arrangement

At bar 4, the kick, hats, and snare fall silent. Follow that break in
the TUI while the bass and pad continue, then export the tracks to
inspect them individually.

## Follow the break in the editor

I'll use `studio.toml` for my audio profile. Give the TUI the path to
yours so it can use your output device. For inspecting the score
and schedule, you can open the file without the profile.
[Set up audio playback](../../how-to/play-with-builtin-synth.md)

```console
neume-tui microhouse.neu --audio-profile studio.toml
```

The *transport* controls playback and tells you the current
position. Press **F5** to start and look at the bar number at the
bottom. The source pane highlights material as it plays, an idea
also used in Strudel [@roos2023strudel]. Open the waveform scope
with **F12** and watch what changes at bar 4. The bass and pad
still make a signal while the drum transients fall away.

Use **F5** to stop and **F6** to rewind for another pass. On that pass,
you can use **F11** to compare loudness around the break, or listen
to the hats relative to the kick as they come back at bar 8.
[Transport and inspector shortcuts](../../reference/tui.md)

## Take the notes to another tool

To edit the tracks in a sequencer, export the arrangement to MIDI. For a
notated pad part, export that voice alone to LilyPond.

```console
neume export -i microhouse.neu -o microhouse.mid -f midi
neume export -i microhouse.neu -o pad.ly -f lilypond --track-name pad
```

Open the MIDI file and find the drum tracks. You should see the
same four-bar gap in each. The LilyPond file contains the pad part
you selected with `--track-name`.
[Export formats](../../reference/file-formats.md)

The [mix checkpoint](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-06-mix.neu)
is the twelve-bar version we've been playing. In the
[long arrangement](https://github.com/neume-lang/neume/blob/main/examples/compositions/microhouse_d_dorian.neu),
you can find the same idea at bars 48 and 96 and compare what the longer
build-up does to the break.

[Next, write a fugue one entry at a time](../12-fugue-midi-effects/index.md).
If you're here for the editor, you can also [practice editing and
launching a smaller piece](../05-tui-tour.md).
