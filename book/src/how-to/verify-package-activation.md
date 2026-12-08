# Verify a structural package from source to inspection

Test package registration with a score that calls the operations you
changed. The cyclical ensemble study checks both role realization and
the resulting schedule.

## Check one authored composition

```console
cargo run --locked -p neume-cli -- parse examples/book/cyclic-interlocking/cycle-flower.neu
cargo test --locked -p neume-book-tests --test cyclic_interlocking_dsl_tutorial
```

The first command resolves the package imports, realizes the roles,
and schedules the material. The second checks the musical relationships
the tutorial relies on. When testing a different package, swap in its
fixture and use the corresponding test with `cargo test --locked -p neume-book-tests`.

| Study | Test target |
| --- | --- |
| Tonal keyboard | `tonal_jazz_tutorial` |
| SATB counterpoint | `satb_counterpoint_tutorial` |
| Ordered serial | `serial_dsl_tutorial` |
| Ratio spectral | `spectral_dsl_tutorial` |
| Directional modal | `directional_modal_dsl_tutorial` |
| Cyclic interlocking | `cyclic_interlocking_dsl_tutorial` |

## Run the complete activation gate

```console
cargo test --locked -p neume-cli --test cross_theory_acceptance
```

The test follows each fixture from parsing through rendering and
inspection. Its checked-in matrix lists the surfaces that each
fixture is expected to reach. If the runtime results differ, inspect
the first disagreeing cell before editing the matrix.
On the included fixtures, expect 70 supported cells and 0 unsupported cells
out of 70.

## Verify that application composition remains open

The cross-theory test runs an application-owned package, `external_echo`,
through the bundled packages' public interfaces. If you're
working on a downstream package, also run the registry tests and run
your fixtures from the application that actually registers it.

```console
cargo test --locked -p neume-package
```

## Verify the documentation layer

If you changed a score in the book, check its snippets and build the
pages. See [Verify the book's executable examples](verify-book-examples.md)
for the commands.

## Interpret a failure

If elaboration fails, check the component's input and output sorts
against the imports the score requests. If realization succeeds but
scheduling fails, check the materialized voices and their routing.
If inspection loses a relationship that the result should retain,
follow its entity ID through correspondence and provenance.
[Package activation reference](../reference/package-activation.md) ·
[The activation checks](../explanation/activation-contract.md)
