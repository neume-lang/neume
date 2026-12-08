# Architecture for contributors

The records below name the owner and contract for each stage between
source and playback. For an example, follow a phrase from parsing to the
schedule and see what the saved project can retain about its events.
[Follow a score from source to sound](../../book/src/explanation/architecture.md)

| If you're changing | Start with |
| --- | --- |
| A musical type, analysis, or realization policy | [Musical structure and realization](generalized-musical-architecture.md) · [Semantic glossary](generalized-musical-glossary.md) |
| Source syntax, typed elaboration, or scheduling | [Language and scheduling](generalized-musical-language-adr.md) · [Crate boundaries](generalized-musical-crate-boundaries.md) |
| Language design and grammar releases | [Neume language evolution](language-evolution.md) |
| A law or musical relationship | [Mathematical contracts](categorical-claims-audit.md) · [Reproducible behavior baselines](generalized-musical-behavior-baselines.md) |
| The frame events sent to a renderer | [Render batch ABI in Rust, C, and WASM](browser-render-abi.md) |
| Storage commits or revision recovery in a browser | [Browser storage fixtures](browser-storage.md) |
| How a native capability maps to the browser or Strudel | [Browser capability inventory](browser-parity.md) · [Strudel comparison and source versions](strudel-parity.md) |
| When browser, integration, and sharing work is planned | [Releases after v0.2](release-sequence.md) |

## Application boundaries

An editor submits source revisions through the application port and
subscribes to the results. Put source revision checks there. An OSC
controller discovers endpoints in the live runtime, where it can read
transport and callback state.
[Application control](../../book/src/reference/application-control.md) ·
[OSC control input](../../book/src/reference/osc-control-input.md)

Run the semantic, rendering, or storage fixture for the behavior under
review. The rendering fixture
runs the portable runtime in an AudioWorklet and checks its samples.
[Browser and integration availability](../../book/src/reference/roadmap-boundaries.md)
