# Browser capability inventory

Use the inventory to identify the browser counterpart of a native task.
A button and a terminal key chord can both request the same compiler
diagnostic. The classification states whether to check the shared result,
the whole interaction, or native behavior through a companion.

Each group names its source owner and lists the relevant features,
commands, aliases, key actions, widgets, focus targets, and synth engines.
The action catalog defines ex-command names, argument hints, and
available surfaces.
[Native workflow assignments](browser-parity.toml) ·
[Action catalog](../../crates/neume-app/src/actions.rs)

| Classification | What to compare |
| --- | --- |
| Exact browser | The semantic result produced by the shared source owner |
| Equivalent browser | The task, its result, and recovery behavior through browser controls |
| Companion | Native behavior accessed through an authorized companion process |
| Inherently native | The native operation and its browser-facing projection or control, if one is provided |
| Outside workflow | An independent distribution concern or design outside the comparison |

The executable browser fixtures and feature reference record current
portable support. The Strudel baseline covers live-coding workflows from
that system.
[Strudel baseline](strudel-parity.md) ·
[Browser fixture scope](README.md#application-boundaries) ·
[Feature availability](../../book/src/reference/roadmap-boundaries.md)

## Verify an inventory change

Run the check from the checkout root. A native concept, action,
widget, focus target, or synth engine needs exactly one assignment
whose source owner exists. Add or update its classification alongside
the change to its owner.

```console
python3 scripts/check-browser-parity.py
```
