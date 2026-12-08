# neume-effect

`neume-effect` represents requests a program can make during interpretation,
such as scheduling a pattern or applying a transform.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

A *term* holds a result or an effect request with a continuation.
To schedule a transformed pattern, pass the transform result to the
scheduling request in the continuation. Supply handlers for both
requests when evaluating the term.

## Highlights

- Nine shared effect families covering scheduling, transformation, bridges,
  schemas, kernels, and related services.
- Sequential free `Term<R>` values.
- Handler composition with domain-specific result types.
- Explicit distinction between unhandled effects and handler failures.

## Use

Use `Term::request` to issue a request whose result determines the next term.
Use `Term::perform` if the continuation only needs to return a value. The
end-to-end tests build terms and run them with handlers chosen by the caller.
[Term constructors](src/term.rs) · [End-to-end handler tests](tests/end_to_end.rs)

## Boundaries

The effect families describe operations on program values. For filters and
other signal processors, see [`neume-dsp`](../neume-dsp/README.md).

## Documentation

See [Effect terms and handlers](../../book/src/explanation/effect-monad.md) and
the [effect-family reference](../../book/src/reference/effect-families.md).

[MIT license](../../LICENSE)
