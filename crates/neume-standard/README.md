# neume-standard

`neume-standard` assembles the tonal, counterpoint, serial, spectral,
modal, and cyclic packages. Call `standard` to borrow the process-wide
application root or `schedule` to schedule a parsed program.

```rust
let program = neume_dsl::parse(
    "bus synth : synth 'default'\nvoice lead on synth = \"60 62 64\"\n",
)?;
let schedule = neume_standard::schedule(&program)?;
assert_eq!(schedule.voices["lead"].len(), 3);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Use `schedule_traced` to retain the trace along with the schedule.
The root uses the same type as a custom application. A caller
that prepares its own locked Wasm extensions can pass the frozen
transform registry to `assemble_with_transform_registry` while
keeping activation and Wasmtime in that caller.

The CLI, TUI, and Python bindings use this workspace crate to
share their standard package choices. Custom applications can
select their own packages through `neume-app`.
[Assembly and examples](src/lib.rs) ·
[Package activation](../../book/src/reference/package-activation.md) ·
[Application root](../neume-app/README.md)

[MIT license](../../LICENSE)
