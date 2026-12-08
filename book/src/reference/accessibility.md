# Accessibility

An LSP-capable editor can show diagnostics alongside the score. The CLI
can play and stop the score and write diagnostics as JSON for use in
another application.
[Use Neume without relying on audio or the TUI](../how-to/use-neume-nonvisually.md)

## Interface guarantees in repository tests

### Keyboard operation

The TUI keymap is a single advertised table. Tests drive every listed chord
through `App::handle_event`, verify modal priority, cover forward and backward
focus movement, and exercise save, diagnostics, and play or stop. The Command
Palette exposes every Neume VS Code command without requiring a pointer.

VS Code's status item uses text and a static icon. Run
`Neume: Describe Language Server Status` for the same state in a standard
editor notification. The editor receives diagnostic severity, source range,
code, and `Help:` hints in ordinary LSP diagnostic messages.

### Color independence

Transport state is text. Focus is named in the status line. Session cells use
distinct shapes for empty, filled, playing, and pending states. Mute, solo,
and record use letters. Diagnostics name severity and code. Audio faults and
recovery reports also appear as text.

### Machine-readable and non-audio state

Here are three ways to inspect `piece.neu` from the terminal.

```console
neume --diagnostic-format json parse piece.neu 2> diagnostics.jsonl
neume check piece.neu --json > check.json
neume play piece.neu --audio-profile studio.toml --verbose
```

Parse diagnostics and command errors appear on standard error as JSON Lines.
`neume check --json` writes one document to standard output, including the
violations when the check exits 1. With `--verbose`, playback writes
newline-delimited status. Live recovery text has one `key=value` record per
line. In JSON mode, look in `details` for the structured probe or
`AudioRecoveryReport`.

These runtime and window records carry the fields an accessibility client can
read from JSON.

| Record kind | Structured evidence |
| --- | --- |
| `runtime_endpoint_degraded` | Exact requested endpoint identity, startup stage, typed reason, and active fallback. |
| `runtime_plugin_callback` | Plugin failure class, track index, plugin generation, and affected parameter when known. |
| `runtime_gui_control` | Plugin attach or detach operation, outcome, track, generation, and stable window identity. |
| `runtime_diagnostic_overflow` | Per-drain and cumulative rejected-record counts, pending count, and fixed capacity. |
| `runtime_diagnostic_coalesced` | Per-drain and cumulative callback-coalescing counts, pending count, and fixed capacity. |
| `window_manager_outcome` | Native request kind, stable window identity, and typed manager disposition. |
| `window_manager_overflow` | Exact number of native window outcomes coalesced after the bounded FIFO filled. |
| `audio_recovery` | Structured recovery probe or complete recovery report, including both `before_report` discard horizons. |
| `audio_recovery_failed` | Exact recovery phase, next action, and error text. |

Use sequence values to correlate records. Concurrent producers may deliver
them out of numeric order, so process every JSON line you receive. Overflow
and coalescing records tell you how many transitions the diagnostic queue
combined or dropped.

## Terminal and assistive technology

Use the CLI and your editor with a screen reader. The full-screen TUI
uses an alternate screen, whose contents a screen reader may expose
differently depending on the terminal. For visual use, `--reduced-motion`
disables source tinting and caps redraws at four per second. The meters
and transport still update while music is playing.

Automated tests cover keyboard dispatch, labels, visual states, and
machine-readable diagnostics. Check the actual editor, terminal, and
assistive technology you intend to use. For instance, a widget test can
show which glyph Neume renders. Your terminal and multiplexer determine
its display width and which key events reach the TUI.
[TUI commands](tui.md) · [Report a barrier](https://github.com/neume-lang/neume/blob/main/SUPPORT.md)
