# neume-steer

To search for a target contour, put the transform argument's expression
path and candidate values in a `Genome`. Pass it to `try_steer_genome`
with a search strategy and a contour objective. Candidates run through the usual
scheduler and the objective uses the registered analyzers.

The chosen candidate is still an ordinary `neume_dsl::Expr`.
You can format it as editable source and see which arguments
changed. Start with the contour objective example and the
search tests to see what the caller supplies.
[Contour score](../../examples/objective_contour.neu) ·
[Search implementation and examples](src/steer.rs) ·
[Generative surfaces](../../book/src/reference/generative-surfaces.md)

The search crate stays in the workspace. It varies the expression
paths you give it. Packages supply their own realization policies
for structural material.

[MIT license](../../LICENSE)
