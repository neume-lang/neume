# neume-tui keybindings

Run with `--reduced-motion` to disable playback tint and cap visual redraws
at four frames per second. The control loop still handles input at 30 Hz.

## Convention

The keymap is **emacs-aligned**: every `Ctrl-<letter>` chord that emacs
binds to a cursor / edit command is reserved for the `tui-textarea`
editor when focus is on the source pane. That covers `C-a / C-b / C-d /
C-e / C-f / C-h / C-k / C-n / C-p / C-t / C-v / C-w / C-y`. Application
chords use `Meta-<letter>` (i.e. `Alt`) as the primary modifier and a
function key as the secondary, so users on terminals that swallow
`Alt` chords (some legacy Linux consoles, web terminals) can still
reach every feature.

`Ctrl-Shift-<letter>` chords are accepted only on terminals that speak
the kitty keyboard protocol (kitty, WezTerm, foot, ghostty, iTerm2
>= 3.5). Every such chord has an `Alt-Shift-<letter>` primary that is
universally reliable, plus a `:`-prefixed ex-command fallback.

## Global chords

| Chord | Action | Notes |
|-------|--------|-------|
| `F1` | Toggle help overlay | Tab through sections with ← / → |
| `F2` | Toggle composition / improv mode | |
| `F3` | Toggle diagnostic pane | Auto-opens on load errors |
| `F4` / `Alt-i` | Open instrument picker | |
| `F5` | Smart play / stop | Context-aware |
| `F6` | Rewind transport | |
| `F7` / `Alt-e` | Open effect picker | |
| `F8` / `Alt-Shift-p` | Open preset picker | Bus must be at cursor |
| `F9` | Toggle plugin parameter pane | |
| `F10` / `Alt-Shift-s` | Toggle master spectrum | |
| `F11` / `Alt-Shift-l` | Toggle LUFS meter | |
| `F12` / `Alt-Shift-w` | Toggle waveform scope | |
| `Alt-Shift-m` | Toggle MIDI / plugin-event monitor | |
| `Alt-Shift-v` / `Ctrl-Shift-L` | Open language-view picker | Primary `Alt-Shift-v`; secondary `Ctrl-Shift-L` requires kitty protocol; fallback `:language` / `:lang` / `:view` |
| `Alt-l` | Toggle log pane | |
| `Alt-x` | Open command bar (`:` prompt) | emacs M-x equivalent |
| `Alt-s` | Save current buffer | |
| `Alt-r` | Reload current buffer | |
| `Alt-o` | Re-open last buffer | |
| `Alt-z` / `Ctrl-_` | Undo command | |
| `Alt-Shift-Z` / `Alt-y` | Redo command | |
| `Alt-g` | Goto position | |
| `Tab` / `Shift-Tab` | Cycle focus | |
| `:` | Open ex-command prompt | See "Ex commands" below |
| `Esc` | Close any open modal / command bar | |

## Ex commands

Type `:` to open the command bar. Press Tab to complete a command.

| Command | Aliases | Action |
|---------|---------|--------|
| `:quit` | `:q` | Exit the TUI |
| `:save` | `:w` | Save current buffer |
| `:open <path>` | `:e` | Open file |
| `:parse` | None | Re-parse current buffer |
| `:export` | None | Export to MIDI / MusicXML / Lilypond / RPP |
| `:schedule` | None | Print Schedule structure |
| `:denote` | None | Print Schema denotation |
| `:theory` | None | Print resolved Theories |
| `:eval <expr>` | n/a | Evaluate persistently; schedule music as a live clip |
| `:goto <bar>` | n/a | Move the composition timeline highlight to a bar number |
| `:help` | `:h` | Toggle help overlay |
| `:language` | `:lang`, `:view` | Open language-view picker |
| `:run` | None | Toggle to improv mode |
| `:genres ...` | None | Genre composition commands (see `neume genres --help`) |
| `:recipes ...` | None | Recipe axis browsing |
| `:midi ...` | None | MIDI port helpers |
| `:macros` | None | List gesture bindings, timing, and current CV calibration readings |
| `:plugin ...` | None | Plugin / VST3 / CLAP helpers |
| `:group ...` | None | Voice group helpers |

## Modal interception

An open modal receives every keypress.

| Modal | Forwarded toggle | Other capture |
|-------|------------------|---------------|
| Help overlay | `F1` / `Esc` | ← / → tabs; ↑ / ↓ scroll |
| Diagnostic pane | `F3` / `Esc` | None |
| Log pane | `Alt-l` / `F9` / `Esc` | None |
| Instrument picker | `F4` / `Alt-i` | Everything else |
| Effect picker | `F7` / `Alt-e` / `Esc` | Filter / select |
| Preset picker | `F8` / `Alt-Shift-p` / `Esc` | Filter / select |
| Language picker | `Alt-Shift-v` / `Ctrl-Shift-L` / `Esc` | ↑ / ↓ navigate; Enter confirms |
| Command bar | `Esc` cancels; Enter dispatches | Filter / tab-complete |
| Tutorial | Enter / → advance; ← / Backspace back; Esc dismiss | None |

## Terminal compatibility

### Where Alt-letter chords work

On every modern terminal (kitty, WezTerm, foot, ghostty, iTerm2,
Alacritty, Windows Terminal, gnome-terminal, Konsole, xterm). On
macOS Terminal.app you must enable **Profiles → Keyboard → Use Option
as Meta key**; otherwise Alt chords arrive as Latin-1 high-bit
characters rather than Meta-prefixed escape sequences.

### Where Ctrl-Shift-letter chords work

Only on terminals that speak the kitty keyboard protocol *and* opt in:

- **kitty**: native, no config.
- **WezTerm**: native, no config.
- **foot**: native, no config.
- **ghostty**: native, no config.
- **iTerm2** ≥ 3.5: enable **Profiles → Keys → General → Report
  modifiers using CSI u**.
- **Alacritty**: requires `[keyboard.bindings]` config entries that
  forward Ctrl-Shift-letter via CSI u sequences.
- **Windows Terminal**: does **not** implement the kitty protocol;
  Ctrl-Shift-letter chords are intercepted by Windows Terminal itself
  (split-pane, copy, etc.) and never reach the application. Use the
  `Alt-Shift-*` primaries or the `:` ex-command fallbacks.
- **macOS Terminal.app**: does **not** implement the kitty protocol;
  use the `Alt-Shift-*` primaries.
- **VS Code integrated terminal**. Use an `Alt-Shift-*` binding or a
  command from the `:` bar.

At startup the TUI requests the kitty protocol via
`PushKeyboardEnhancementFlags(DISAMBIGUATE_ESCAPE_CODES |
REPORT_ALTERNATE_KEYS | REPORT_EVENT_TYPES |
REPORT_ALL_KEYS_AS_ESCAPE_CODES)`; on a terminal that ignores the
request the request itself is silent and the keymap automatically
falls back to the F-key and `Alt-Shift-*` primaries.

### Specific known interceptions

| Terminal | Chord intercepted by the terminal |
|----------|-----------------------------------|
| iTerm2 (default) | `Cmd-*` for tabs, splits, profile switches |
| Terminal.app | `Cmd-*` for tab management |
| Windows Terminal | `Ctrl-Shift-T` (new tab), `Ctrl-Shift-W` (close pane), `Ctrl-Shift-D` (duplicate pane), `Ctrl-Shift-Plus` / `-` (font size) |
| GNOME Terminal | `Ctrl-Shift-T` (new tab), `Ctrl-Shift-W` (close tab), `Ctrl-Shift-N` (new window) |
| tmux (default prefix `Ctrl-B`) | `Ctrl-B *` |
| GNU screen (default prefix `Ctrl-A`) | `Ctrl-A *` |

For tmux / screen users: the application uses `Ctrl-A` / `Ctrl-B` only
inside the source-pane editor (emacs cursor commands). Outside the
editor these chords are unused, so the multiplexer prefix doesn't
collide with TUI commands.

## Design rationale

1. **Primary chord by function key**: every overlay has an `F`-key as its
   primary chord because F-keys arrive uninterpreted on every terminal
   without requiring modifier-protocol opt-in.
2. **Secondary chord by Meta-letter**: emacs-aligned Meta chords for users
   who prefer one hand on the keyboard.
3. **Tertiary chord by `:`-command**: for terminals that intercept
   everything else, the ex-command prompt is always reachable via `:`.
4. **No `Ctrl-letter` chords outside the editor**: every `Ctrl-letter`
   is reserved for the `tui-textarea` editor (emacs cursor / edit
   commands).
5. **Esc never quits**: closing modals only; quit is explicit via
   `:quit` / `:q` so accidental Esc doesn't lose work.
