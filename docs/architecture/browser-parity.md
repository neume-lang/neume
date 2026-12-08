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

## Measure the portable compiler

The standard-package score fixture measures the core module before a
browser loads its editor, media, and audio worker. Build an optimized
freestanding module using a WebAssembly-capable Clang, then strip the
symbol sections from a copy for the transfer measurement.

```console
CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar \
  cargo build --locked --release -p neume-standard --example portable_scores \
  --target wasm32-unknown-unknown
llvm-strip --strip-all -o /tmp/neume-portable-scores.wasm \
  target/wasm32-unknown-unknown/release/examples/portable_scores.wasm
```

With Rust 1.97.0 and Node 24.10 on Apple Silicon, this fixture measured
12.13 MB before stripping and 10.99 MB after. The stripped module
compressed to 2.73 MB with gzip and 1.74 MB with Brotli at Node's
defaults. The note-event digest agreed with the native build before and
after stripping. Record compressed transfer size separately from expanded
size, and measure startup again in the hosted browser and on its first
offline reload.
