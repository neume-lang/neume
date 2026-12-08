# Switch semantic translation routes in the TUI

Open a pattern through a *route* to edit it in Tidal while retaining its
place in the Neume score. A route selects both the material and the
target language. A pitched phrase may be available as both a timed score
and a cyclic pattern.

## Open the picker

Type `:language` in the command bar. `:lang` and `:view` open the
same picker. The shortcuts are **Alt-Shift-V** on ordinary terminals
and **Ctrl-Shift-L** under the Kitty keyboard protocol. Use the arrow
keys, then Enter. Esc closes the picker.

## Read the route labels

Choose **SuperCollider (annotated score)** for timed notes or
**SuperCollider (cyclic pattern)** for repetition. The picker tries each route on the current document with
the default no-loss policy, so its contents can change when you edit.

## Edit a routed text document

Make a small change in the rendered text. Save with **Alt-s** or
`:save`, then open the Neume view. For instance, after you change
one pitch in a pattern, look for the new pitch in the same voice
on the original bus. The bus and other state outside the editable
part of the route are retained in the route's *complement*.

If the native edit doesn't fit the route, the switch keeps your text
in the current buffer and names the failure. Undo the edit or revise
it, then try switching again.

## Understand which targets are absent

Use the CLI for standard MIDI because its output is binary. Likewise,
a tuning (SCL) route requires tuning data. A chord list by itself
has no voices or onsets to put into MusicXML, and a dynamic Tidal
orbit can't be projected into a fixed bus route. For explicit
loss policies on a score, use `neume convert`.
[Translation routes and supported forms](../reference/foreign-languages.md)

## Follow playback highlighting

Start the transport and look at the active target. The TUI highlights
a mini-notation token in Tidal or a score-event field in Csound
as the Neume event plays. To check what the other engine does with the
file, run that engine with the exported source.
[Render a Csound score](render-to-files.md#render-a-score-with-csound)

[Translate one phrase](../tutorials/04-language-views.md) ·
[How complements work](../explanation/foreign-bridges.md)
