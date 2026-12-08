# neume-tui

Edit a score in Composition mode and see the notes highlighted as they
play. Switch to Improvisation mode for the clip and scene grid. The TUI
uses the CLI's compiler and scheduler, and keeps the last valid schedule
while you fix a diagnostic.

You can run the TUI from the workspace. Give it an audio profile
for your output device when you want to hear the piece.

```sh
cargo run --locked -p neume-tui -- examples/book/foundations/02-first-track.neu \
  --audio-profile /path/to/studio.toml
```

Try **F5** to hear the four-bar track. Edit one pitch and press
**Alt-r** to reparse, then hear where the new note falls. You can
also launch parts in a scene, inspect the event schedule, mix
tracks, host effects and instruments, switch language views,
and save a project. The tour gives you a short score to try
those first edits.
[Edit and launch a track](../../book/src/tutorials/05-tui-tour.md) ·
[Keybindings](KEYBINDINGS.md) · [TUI reference](../../book/src/reference/tui.md)

Use `:audio-profile status` to inspect stream and recovery state.
For less visual motion, open with `--reduced-motion`. It disables
playback tint and caps redraws at four frames per second, while
input and control continue at 30 Hz. The status line still names
the focused pane, transport state, and audio fault status. See
the reference for automatic reparsing, file watching, and cut,
quantized, or crossfade swaps.
[Accessibility](../../book/src/reference/accessibility.md) ·
[Install the TUI](../../book/src/how-to/install.md)

Build the native executable from the workspace to work on the TUI.

[MIT license](../../LICENSE)
