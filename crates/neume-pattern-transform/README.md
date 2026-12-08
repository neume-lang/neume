# neume-pattern-transform

A `PatternTransform` works on timed MIDI events. Swing shifts offbeats,
accent changes velocity, and other transforms change phrase timing or
density. Each receives typed arguments and a `PatternTransformContext`
with timing and seed information.

Use `PatternTransformRegistry::apply` to invoke an installed transform
by name. To see the transforms available in the standard CLI assembly,
run the following from the repository root.

```sh
cargo run --locked -p neume-cli -- transforms list
```

These operations work on `Pattern<MidiEvent>`. See `neume-transform`
for typed terms over structures such as a musical diagram, including
operations that retain a lawful focus and a derivation trace. Both
crates live in the source workspace.
[Apply transforms](../../book/src/how-to/apply-transforms.md) ·
[Transform catalogue](../../book/src/reference/transforms.md) ·
[Chained transform examples](tests/chained.rs)

[MIT license](../../LICENSE)
