# Neume fuzzing

Choose a fuzz target for the input its parser accepts. `native_and_mini`
exercises `.neu` source and mini-notation. `score_importers` exercises
three interchange formats.

Install the runner and list the targets from the checkout.

```console
cargo install cargo-fuzz --locked
cargo fuzz list
```

Use a nightly toolchain for fuzzing. The command below runs the native
source target until you interrupt it.

```console
cargo +nightly fuzz run native_and_mini
```

| Target | Input |
| --- | --- |
| `native_and_mini` | Neume source and mini-notation |
| `foreign_text` | Native and foreign grammar-backed source |
| `score_importers` | MusicXML, Standard MIDI File, and Scala tuning |
| `panproto_decoders` | Structural Panproto values |
| `project_json` | `.neume-project` JSON |
| `extension_manifest` | Extension manifest TOML |
| `osc_input` | Bounded OSC message and bundle datagrams |

Look for crashes and timeouts under `fuzz/artifacts/<target>/`. When a
small input still triggers the problem, add a regression test in the crate
that reads it. [Target definitions](Cargo.toml)
