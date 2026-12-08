# neume-cyclic

`neume-cyclic` describes recurring musical time with an ordered cycle,
marked strokes, and parts that play complementary roles.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

In *Cycle Flower*, one part marks the cycle and two parts alternate.
Set the cycle's punctuation, then distribute events with a role scheme and
density plan. The cycle retains its anchor as density changes.

## Highlights

- Pointed `CycleForm` integration and nested cycle hierarchy.
- Complementary and interlocking role assignment.
- Density changes constrained by role coverage and cycle completeness.
- Package registration without chord, scale, or Western voice-leading
  assumptions.

## Use

Run the example to inspect the realized parts. For the corresponding `.neu`
workflow, start with four pulses and add the roles one at a time in the book.

```console
cargo run -p neume-cyclic --example cycle_flower
cargo test -p neume-cyclic --test global_realization
```

[Example](examples/cycle_flower.rs) ·
[Realization tests](tests/global_realization.rs)

## Boundaries

The general package supplies cycle and role operations. Named traditions
need their own musical vocabulary and constraints. This crate also contains
the separate Javanese package entry point.
[Package assembly](src/javanese_package.rs)

## Documentation

See the [cyclic interlocking tutorial](../../book/src/tutorials/16-cyclic-interlocking/index.md)
and [Representing traditions](../../book/src/explanation/representing-traditions.md).

[MIT license](../../LICENSE)
