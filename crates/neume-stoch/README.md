# neume-stoch

If two voices draw from a single random stream, adding a draw
to one voice can shift the results in the other. Use `SeedPath` to derive
a separate stream for each part. Derive a `child` from the root seed using
the part or operation's `SeedLabel`.
Draw from that path or pass its RNG to the operation.

`Mass` checks exact probability mass. The crate also contains
weighted transitions, stochastic kernels, walks, and modular
sieves. An application supplies the musical interpretation of
their states and transitions. The workspace uses these
primitives to make a variation reproducible from its seed.
[Seed derivation code and examples](src/seed.rs) ·
[Generative surfaces](../../book/src/reference/generative-surfaces.md)

[MIT license](../../LICENSE)
