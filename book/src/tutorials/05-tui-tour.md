# Edit and launch a track in the TUI

Change a note in the [four-bar track](02-first-track.md) while it plays
in the TUI. Then set up two *scenes*, sets of clips you can launch
together. Use one scene for the drums and another that includes bass.
[Arrangement and session](../explanation/arrangement-vs-session.md)

## Change a note

Make a working copy with the command below or copy your own
`first-track.neu`. I'm using `studio.toml` for the output
profile. Give the TUI the path to yours.
[Set up audio playback](../how-to/play-with-builtin-synth.md)

```console
cp examples/book/foundations/02-first-track.neu live.neu
neume-tui live.neu --audio-profile studio.toml
```

Press **F5** to play the track in composition mode. Listen for
C in the bass, then change `c3` to `d3` in that voice. The TUI
continues to play the earlier schedule while you type. Press
**Alt-r** to reparse. Now you should hear D in C's old slot,
just after beat 3. The kick, snare, and hats give you the
same beats to count against. Save with **Alt-s**.

If the edit doesn't go through, press **F3** and read the
diagnostic before reparsing. Once you've got the change working,
try `:autoreparse on` in the command bar and make one more
pitch change. After a pause, the TUI reparses it for you.
`:autoreparse off` puts that step back under manual control.
[Live editing and swap controls](../reference/tui.md#ex-command-bar)

## Give the drums a scene of their own

Stop playback with **F5**, append the two scenes, and reparse.

```neume
loop 'drums_only' voices [kick, snare, hats]
loop 'with_bass' voices [kick, snare, hats, bass]
```

A `loop` makes the selected voices available as clips. Use
**F2** for improv mode, focus the scene grid, and move to
`drums_only` with the arrow keys. Use **Shift-Enter** to launch
the whole scene. When you're ready to hear the bass, enter
`:launch with_bass`.

## Choose when the bass comes in

Use *launch quantization* to cue the bass between beats and have it
enter on a downbeat. With the drums playing, set `:quantize 1` and cue
the bass early. Count where its phrase starts. Then try the same cue
with `:quantize none` and listen for the bass to come in mid-bar.

[Track with two scenes](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/03-live-scenes.neu) ·
[Scene controls and keybindings](../reference/tui.md)

[Translate one phrase to another language](04-language-views.md).
