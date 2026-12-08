# neume-modal

A `DirectionalFramework` specifies points of emphasis and characteristic
gestures. A `MelodicRoute` gives their order and direction. Use
`analyze_route` to check the moves against the framework and
`project_route` to represent them in a musical diagram.

Try the short Yaman opening from the repository root. The example keeps
the route and realization policy in the score, so you can compare the
notes played with how the phrase is described.

```sh
cargo run --locked -p neume-cli -- play \
  examples/book/directional-yaman/pedagogical-opening.neu \
  --output /tmp/directional-yaman.wav --seconds 8
```

The Rust models and package registrations live in this workspace. The
Yaman tutorial explains which register bands, poles, and cadences the
teaching model chooses and where you can listen to the tradition itself.
[Directional Yaman](../../book/src/tutorials/15-directional-yaman/index.md) ·
[Representing traditions](../../book/src/explanation/representing-traditions.md) ·
[Framework and route API](src/lib.rs)

[MIT license](../../LICENSE)
