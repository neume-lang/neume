# TUI

Run `neume-tui FILE.neu` to edit a score and inspect its schedule. Press
F2 to switch to the session grid for performance. Use
`--audio-profile PROFILE.toml` to select live playback devices. Omit the
file to open an empty buffer. In a checkout, pass the same arguments
after `cargo run --release -p neume-tui --`.

Add `--reduced-motion` to disable animated source playback tinting and limit
visual redraws to four frames per second. Input and the 30 Hz control loop stay
responsive.

## Layout

The source pane sits on the left. Open inspectors on the right with
the function keys. The status bar shows the transport, current bar,
active section, focused pane, mode, and last message.

Press F1 for the key bindings. Open the command bar with `:` or Alt-x.

## Modes

| Mode | What it is for |
| --- | --- |
| **Composition** | Editing the `.neu` source. The source pane has primary focus. Most function keys are inspector toggles. |
| **Improv** | Performing the file as a session. The scene grid expands and exposes clip launch and track controls. |

Toggle modes with **F2**. The active mode is shown in the status bar.

MIDI scene banks launch through the Improv grid. A single incoming
CC can also change a plugin or DSP parameter through another route.
If a law fails on reload, F3 shows the counterexample while the last
valid session remains active.
[Two-knob performance patch](../how-to/route-midi-in.md#map-two-knobs-to-phrases-and-effects)

Run `:macros` to list the score's macro names, gesture sources, and
timing. For a CV route, each command invocation reads the latest
captured input and its mapped gesture value. Alt-l opens the log
with the full list. Use Improv to watch the scene launches and F9
on the destination track to inspect parameter values.
[Calibrate CV and bind a gesture](../how-to/route-cv-in.md#calibrate-the-range)
[Play a shared two-knob macro](../how-to/route-midi-in.md#play-a-shared-two-knob-macro)

## Universal keybinds

These bindings work in either mode and from any pane.

| Key | Action |
| --- | --- |
| `F1` | Help overlay (cheat-sheet of every keybind). |
| `F2` | Toggle composition / improv. |
| `F3` | Diagnostic pane (parse / schedule errors). |
| `F5` | Play / stop toggle. Universal: works with focus in the source editor. |
| `Ctrl-Space` | Same as F5, alternative chord. |
| `F6` | Rewind to bar 0. |
| `F9` | Plugin parameter pane. |
| `F10` | Spectrum analyser overlay. |
| `F11` | LUFS / true-peak meter overlay. |
| `F12` | Waveform scope overlay. |
| `:` | Open the command bar (vim convention). |
| `Alt-x` | Open the command bar (emacs convention). |
| `Esc` | Close whichever overlay is on top. |

## Composition-mode keybinds

| Key | Action |
| --- | --- |
| `Alt-s` | Save the current buffer. |
| `Alt-r` | Reparse. |
| `Alt-o` | Reload from disk. |
| `Alt-l` | Toggle log pane. |
| `Alt-z` | Command-level undo. |
| `Alt-Shift-Z` (or `Alt-y`) | Command-level redo. |
| `Ctrl-_` | Command-level undo (emacs alias). |
| `Alt-Shift-V` | Open the language-view picker. |
| `Ctrl-Shift-L` | Open the language-view picker (Kitty-protocol terminals only). |
| `F4` (or `Alt-i`) | Instrument picker. |
| `F7` (or `Alt-e`) | Effect picker. |
| `F8` (or `Alt-Shift-P`) | Preset picker. |
| `Alt-Shift-S` | Spectrum overlay (alt to F10). |
| `Alt-Shift-L` | LUFS overlay (alt to F11). |
| `Alt-Shift-W` | Scope overlay (alt to F12). |
| `Alt-Shift-M` | MIDI / plugin event monitor. |
| `Backspace` (focus outside editor) | Rewind. |

Inside the source pane (focus on the source editor), [tui-textarea](https://github.com/rhysd/tui-textarea)'s emacs-style bindings apply: `Ctrl-a` start of line, `Ctrl-e` end of line, `Ctrl-k` kill to end of line, `Ctrl-y` yank, `Ctrl-u` / `Ctrl-r` undo / redo character edits.

## Improv-mode keybinds

| Key | Action |
| --- | --- |
| `Space` | Play / stop toggle whenever focus is not on the source editor. |
| `Enter` | Launch the clip at the cursor (track + scene) on the next quantize boundary. |
| `Shift-Enter` | Launch the whole scene under the cursor. |
| `Ctrl-Enter` | Stop the track under the cursor. |
| Arrow keys | Move the cursor through the scene grid. |
| `m` | Mute the track under the cursor. |
| `s` | Solo the track under the cursor. |
| `r` | Arm / disarm the track under the cursor. |
| `[` / `]` | Nudge BPM down / up (hold `Shift` for the coarse step). |
| `+` / `-` | Nudge the track fader up / down. |
| `,` / `.` | Nudge the track pan left / right. |
| `1`-`9` | Launch scene N by index. |
| `q` | Cycle the launch-quantize setting. |
| Function keys | Same as composition mode (inspectors). |

## Ex-command bar

`:` or `Alt-x` opens it. Tab cycles completions, including aliases. Up and Down navigate history.
Once you type a full command name, the bar shows its arguments and explains
known prerequisites, such as a missing schedule or unsaved edits. The hint
stays outside the text you edit.

### Composition mode commands

| Command | Action |
| --- | --- |
| `:parse` | Re-parse and show the declaration summary. |
| `:autoreparse on [MILLISECONDS]` (alias `:auto-parse`) | Opt into debounced reparsing after source edits. The default delay is 150 ms. |
| `:autoreparse off` | Disable editor-buffer automatic reparsing. This is the default. |
| `:watch on \| off` | Enable or disable bounded polling of the bound source file. Watching is off by default. |
| `:swap-policy session` (alias `:swap`) | Follow the scheduled session's launch boundary. This is the default. |
| `:swap-policy cut` | Apply eligible sparse edits at the next audio boundary. |
| `:swap-policy boundary <none \| 1/16 \| 1/4 \| 1/2 \| 1>` | Apply eligible sparse edits at an explicit musical boundary. |
| `:swap-policy crossfade TICKS` | Crossfade an eligible sparse edit over a positive tick duration. |
| `:save [PATH]` (alias `:w`) | Save the buffer. |
| `:open PATH` (alias `:e`) | Open a different file if the buffer has no unsaved changes. |
| `:open! PATH` (alias `:e!`) | Discard unsaved edits and open a different file. |
| `:export <fmt> <path> [--voice NAME] [--bpm N] [--ppq N]` | Export to `midi` / `lilypond` / `musicxml` / `rpp`. |
| `:schedule` | Dump the schedule pass output. |
| `:denote` | Dump the denote-to-Schema output. |
| `:theory` | Print the active theory model with axiom-check results. |
| `:eval EXPR` | Evaluate in a persistent seeded session; music becomes a live clip. |
| `:goto BAR` | Move the composition timeline highlight to a bar number. |
| `:help` (alias `:h`) | Help overlay. |
| `:language` (aliases `:lang`, `:view`) | Open the language-view picker. |
| `:run` | Switch between composition and improv, like F2. |
| `:save-project [PATH]` | Snapshot runtime state to a `.neume-project`. |
| `:load-project PATH` | Apply a `.neume-project` to the runtime. |
| `:click on \| off` | Click track. |
| `:count-in BARS` | Arm an N-bar count-in. |
| `:panic` | Send a MIDI all-notes-off request to silence stuck notes. |
| `:quit` (alias `:q`) | Exit if the buffer has no unsaved changes. |
| `:quit!` (alias `:q!`) | Discard unsaved edits and exit. |

### Automatic source revisions

Automatic reparsing is opt-in. Each source edit advances one monotonic buffer
generation and replaces any older pending generation before parsing begins.
Only the newest generation reaches the existing parse, schedule, sparse-delta,
or full-reload path. `:parse`, `Alt-r`, and saving cancel a pending automatic
revision and process the current buffer immediately.

`:watch on` polls the currently bound source file on the TUI's existing tick.
When the source changes on disk, the TUI loads it into an unmodified
buffer and reparses it after the edit delay. If the editor contains
unsaved changes, the TUI reports an explicit conflict and retains both the
editor text and the sounding revision. Use save to keep the editor version or
`Alt-o` to reload the disk version. Invalid automatic or watched source keeps
the last-known-good sound and publishes the normal source diagnostic.

The selected `:swap-policy` affects eligible sparse deltas only. Structural
changes still use full session replacement. `neume-live::SwapPolicy`
controls crossfade timing and quantization.

### Improv mode commands

| Command | Action |
| --- | --- |
| `:play` / `:stop` | Transport. |
| `:seek BAR` | Jump transport to bar. |
| `:rewind [N]` (aliases `:rew`, `:re`) | Rewind to zero or step back N bars. |
| `:ff N` (aliases `:fast-forward`, `:forward`) | Step forward N bars. |
| `:bpm N` | Change tempo. |
| `:meter N/M` | Change time signature. |
| `:quantize none\|1/16\|1/4\|1/2\|1` | Launch immediately or on the next sixteenth-note, beat, half-bar, or bar boundary. |
| `:launch SCENE` | Launch a scene by name or index. |
| `:rec arm TRACK` / `:rec disarm TRACK` | Arm a track for input capture or finish its recording. [Record a take](../how-to/record-audio-input.md) |
| `:tap` | Tap-tempo a beat. |
| `:mute TRACK` / `:solo TRACK` | Mute / solo a track. |
| `:vol TRACK DB` / `:pan TRACK X` | Track fader / pan. |
| `:send TRACK SEND_INDEX DB` | Set the level of an existing send. |
| `:send-add TRACK TARGET AMOUNT_DB [pre\|post]` | Add a send to a bus target. |
| `:send-remove TRACK SEND_INDEX` | Remove a send by index. |
| `:send-mode TRACK SEND_INDEX pre \| post` | Select the send tap before or after the fader. |
| `:send-enable TRACK SEND_INDEX on \| off` | Enable or bypass a send. |
| `:stop-track TRACK` | Stop a track. |
| `:save-snapshot PATH` / `:load-snapshot PATH` | Improv-mode state snapshot. |
| `:audio-profile status` (alias `:aprofile`) | Show the selected path, exact negotiated input and output facts, and fallback count. |
| `:audio-profile list` | Show the factual device catalog with persistent identities and supported configurations. |
| `:audio-profile PATH` | Select an explicit profile and intentionally restart the runtime. |
| `:audio-profile reopen` | Reload the selected profile and reopen only the exact saved configuration. |
| `:synth-program TRACK PRESET` (alias `:prog`) | Change a track's synth preset live. |
| `:cue NAME` | Fire a cue. |
| `:meta` | Show program metadata. |
| `:cues` / `:mods` (alias `:modulations`) / `:automation` (alias `:autos`) | List cues, modulators, or automation points. |
| `:sends` / `:constraints` / `:tracks` | List sends, constraints, or tracks. |
| `:macros` | Show macro bindings, gesture timing, and the latest CV readings. |
| `:theory-overrides` (alias `:overrides`) | Show the scoped theory overrides in the source. |
| `:errors` (alias `:diag`) | Toggle the diagnostic pane. |
| `:tutorial` | Start the in-TUI tutorial overlay. |
| `:scope [TRACK\|master\|window\|scale\|trigger]` | Open the waveform scope. Select a track or master tap, or cycle a display setting. |
| `:monitor [clear\|pause\|filter TEXT]` (alias `:midi-monitor`) | Open the MIDI and plugin event monitor. Optionally clear events, toggle pause, or filter the list. |

### Undo and checkpoints

The TUI keeps a live command history and a source buffer history. If you move
a fader accidentally, use the command history. If you want to revisit an
earlier version of the source buffer, use a checkpoint.

The editor accepts up to 4 MiB of UTF-8 source and retains up to 32
checkpoints within a 16 MiB history budget. The current text, last compiled
revision, and revision adopted by the runtime can differ. A failed
compile keeps the draft visible and leaves the previous runtime active.

| Command | Action |
| --- | --- |
| `:undo` / `:redo` | Undo or redo a live command. |
| `:undo-list` (alias `:edit-log`) | Open the command undo list. |
| `:undo-buffer` (alias `:buffer-undo`) | Restore the preceding source buffer checkpoint. |
| `:checkpoint [LABEL]` | Record the current source buffer, optionally with a label. |
| `:history` | Show the runtime undo log and distinguish undoable entries from view-only entries. |

### Cross-mode commands

| Command | Action |
| --- | --- |
| `:plugin-list [TRACK]` | List a track's plugin parameters. With no track, use the focused plugin. |
| `:plugin-param TRACK PARAM_INDEX VALUE` | Set a plugin parameter live. |
| `:plugin-map ...` / `:plugin-unmap ...` | Manage MIDI parameter mappings. |
| `:plugin-midi-map [TRACK]` | Show the plugin's reported MIDI-to-parameter mapping for the named track or focused plugin. |
| `:gui open \| close \| toggle TRACK` | Control a track's native plugin window. |
| `:genres list [FILTER]` / `:genres show NAME` | List names, optionally filter by substring or ancestor, or read a genre definition. |
| `:genres tree NAME` / `:genres path NAME1 NAME2` | Inspect refinement ancestry or list shared ancestors. |
| `:genres compose NAME1 NAME2 [NAME ...]` | Show the result of a default-mediated genre merge. |
| `:genres punctuations list` / `:genres role-schemes list` | List registered activations. Substitute `show NAME` for the details of an entry. |
| `:recipes [-a AXIS] [NAME]` | List recipes on an axis or look up a named recipe. The default axis is pitch. |
| `:olog concepts` | List registry concepts. |
| `:olog path QUERY` / `:olog path FROM TO` | Run a named architecture query or find a directed path between two concepts. |
| `:olog realizes RESULT.json SOURCE_ENTITY` | Follow the correspondence branches from an abstract entity to the concrete entities that realize it. |
| `:olog introduced-by RESULT.json CONCRETE_ENTITY` | Show which transform introduced a concrete entity. |
| `:olog competing-analyses OVERLAY.json...` | Find regions with competing analyses. |
| `:olog doubling REQUEST.json RESULT.json SOURCE_ENTITY` | Inspect the policy and provenance of a one-to-many realization. |
| `:olog package RESULT.json OPERATION` | Look up the packages attributed to a structural operation. |
| `:group new NAME TRACK1,TRACK2 [submix]` / `:groups` | Create a group or list the groups. |
| `:group vol NAME DB` / `:group pan NAME VALUE` | Set a group's gain or pan. |
| `:group mute NAME` / `:group solo NAME` / `:group rm NAME` | Toggle mute or solo, or remove a group. |
| `:midi-input list` / `:midi-input open PORT` (alias `:midi-in`) | List inputs or open one whose name contains `PORT`. |
| `:midi-route SOURCE [FILTER] -> TARGET` / `:midi-activity` | Bind a MIDI route or show input activity. |
| `:midi-clock master on PORT` / `:midi-clock slave on PORT` / `:midi-clock off` (alias `:mck`) | MIDI clock master or slave. |

Group gain, pan, mute, and solo take effect on the next audio block. A VCA
applies gain and pan to its member tracks. A submix applies them to the
summed bus. Mute and solo follow group membership.

## Inspectors

| Overlay | Toggle | What it shows |
| --- | --- | --- |
| Help | `F1` | Cheat-sheet of every keybind, grouped by category. |
| Diagnostics | `F3` | Parse / schedule errors with byte-range highlights in the source pane. |
| Plugin pane | `F9` | Instrument or effect parameters for the focused track. |
| Spectrum | `F10` / `Alt-Shift-S` | FFT spectrum analyser, log-frequency, dBFS. |
| LUFS | `F11` / `Alt-Shift-L` | Integrated LUFS, short-term LUFS, true-peak (L/R, dBTP). |
| Scope | `F12` / `Alt-Shift-W` | Stereo waveform scope. |
| MIDI monitor | `Alt-Shift-M` | Live MIDI / plugin event stream. |
| Preset picker | `Alt-Shift-P` | Selectable list of synth presets. |
| Effect picker | `Alt-e` | Selectable list of DSP effects to add to a chain. |
| Instrument picker | `Alt-i` | Selectable list of installed VST3 / CLAP / built-in instruments. |
| Tutorial overlay | `:tutorial` | In-app step-by-step tour. |
| Log pane | `Alt-l` | The log line buffer (parse messages, plugin diagnostics, etc.). |

## Playback highlighting

As the transport advances, the source pane lights up the currently-playing
voices and tokens. The mechanism is documented at [Explanation: playback
highlighting](../explanation/playback-highlighting.md). When the active
language view is non-native (Lilypond, ABC, SuperCollider, Csound, Tidal,
TidalMini), the highlighting follows whichever foreign tokens correspond to
firing events; see [`crates/neume-tui/src/playback_highlight.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-tui/src/playback_highlight.rs).

With `--reduced-motion`, the tint is disabled and redraw frequency is capped.
Transport remains explicit text as `PLAYING` or `STOPPED`, and state changes
caused by input still redraw immediately.

## Accessibility boundary

Reach every advertised command through a function key, an Alt chord,
or the command bar. The status line names the focused pane and prints
the transport state. Diagnostics include severity and code. Session
cells use distinct shapes, and mute, solo, and record use letters.
Audio fault messages report that transport stopped and notes were silenced. Exact recovery reports include the gap and retained-state evidence.

No repository test proves alternate-screen TUI behavior with a screen reader.
For a nonvisual workflow, use an LSP editor and the CLI as described in [Use
Neume without relying on audio or the TUI](../how-to/use-neume-nonvisually.md).
The [accessibility status](./accessibility.md) records the complete audit.

## See also

- [Reference: CLI](./cli.md)
- [Tutorial: a live-coding tour of the TUI](../tutorials/05-tui-tour.md)
- [How-to: switch language views](../how-to/switch-language-views.md)
- [Reference: accessibility status](./accessibility.md)
