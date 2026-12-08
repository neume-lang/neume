# neume-realize

A *realization* supplies the concrete choices left open by a musical
structure. For a chord sequence, those choices might be the pitches
and registers played by each voice. A `RealizationPolicy` distinguishes
constraints a candidate must satisfy from costs used to choose among
candidates. `RealizationEngine::realize` generates bounded candidate
layers, applies the policy, and compares paths with deterministic
ranking and exact costs.

Start with a package's generator and policy, then inspect the selected
path with `RealizationInspection`. The inspection carries alternatives,
hard rejections, anchors, and the frozen prefix when a live horizon
limits the search. Assignment and correspondence records let you
follow a realized output back to its source, including cases where
one source leads to several outputs or several sources share one
output.

The engine tests exercise candidate generation and global selection, including
the reasons candidates are rejected. Neume can save and validate an
event-bearing plan, then reuse the chosen events for playback, rendering,
export, highlighting, and history.
[Engine examples](tests/engine.rs) ·
[The realization boundary](../../book/src/explanation/realization-boundary.md) ·
[Structural system](../../book/src/reference/structural-system.md)

The engine lives in the workspace. The package supplies the musical
meaning of a candidate and the engine supplies the shared evaluation
and materialization protocol.

[MIT license](../../LICENSE)
