# Effect terms and handlers

The evaluator uses `Term` to represent a pure result or a pending
request with a continuation. A handler supplies the response before
evaluation follows the continuation. This is the shape of the free
monad over sequential effect requests. The tests compare requests,
responses, and the result under deterministic handlers.

## Effect signature

`EffectFamily` has nine variants.

```text
sched, transform, bridge, schema, kernel, recipe, bus, param, rand
```

An `Effect` stores the family, a string operation kind, and a
`panproto_gat::ModelValue` argument payload. `effect_theory()` exposes
one generic `perform_*` operation per family. The family tag
identifies the request. The installed handler interprets the
operation kind.

## Term representation

```rust,ignore
pub enum Term<R> {
    Pure(R),
    Impure {
        effect: Effect,
        continuation: Box<dyn FnOnce(ModelValue) -> Term<R> + Send>,
    },
}
```

Binding applies the function to a pure result. For a pending request,
it keeps the head effect and composes the function with the continuation.

```text
bind(Pure(x), k) = k(x)

bind(Impure(e, c), k)
  = Impure(e, value -> bind(c(value), k))
```

## Current law evidence

The unit tests in `neume-effect/src/term.rs` exercise left and right
identity, the head effect through a bind, and reproducible random
draws. The property tests in
`neume-effect/tests/observational_laws.rs` generate bounded
sequential terms and continuations across all nine families. They
check left identity, right identity, and associativity by comparing
the ordered effect and response trace and the final result. The
same suite checks associativity and both identity laws for handler
chains, including unhandled requests and terminal failures.

The test domain is the generated terms and deterministic handlers.
The observation compares the behavior of the continuation after a
response. For the bundled `Option` model, the `neume-cat` checker
checks the Kleisli laws over a supplied finite base, wrapped carrier,
and closed arrow carrier.
[Effect term source](https://github.com/neume-lang/neume/blob/main/crates/neume-effect/src/term.rs) ·
[Observational law tests](https://github.com/neume-lang/neume/blob/main/crates/neume-effect/tests/observational_laws.rs)

## Handler interpretation

A handler returns a `ModelValue`, an `Unhandled` result, or a
`Failed` result. A chain responds to `Unhandled` by trying its next
handler. It propagates a returned value or a failure. `NeverHandler`
returns `Unhandled` for every request, making it an identity for
left-biased fallback composition.
[Handler composition evidence](https://github.com/neume-lang/neume/blob/main/docs/architecture/categorical-claims-audit.md)

## Source-declared operations

A score can declare its own operation, such as
`effect pedal.read(): Integer`. The DSL checks that request against
the instance's signature and includes the instance in the enclosing
function's effect row. An open row carries the caller's residual
requests. When a request reaches a handler, its clause can resume the
suspended computation with an answer and a branch-local state.
The declared resumption limit can allow a clause to run several
branches and combine their results into its answer.

The score compiler prepares these operations before playback.
A handled pattern becomes scheduled musical material and a MIDI
mapping becomes a table of values or transitions. The application
attaches any foreign handler used during that preparation.
[Checked effect rows and handlers](../../reference/checked-effects.md) ·
[Rehearse effect handlers with a MIDI knob](../../how-to/rehearse-effect-handlers.md)

## Laws of a score's handlers

For each input tuple in a `.neu` law check, preparation evaluates a
pair of closed observations. Each starts with its own copy of the
same initial handler state. The check compares their data results.
To compare state changes, read the state in each observation and
include it in the value you return. A foreign operation runs against
the versioned provider binding used by the rest of the score.

The law covers the written domain. For a seven-bit MIDI mapping,
the full integer range covers every possible incoming value.
A stateful check can also supply the old level as an input. For
example, the eight-step feedback law checks all 16,384 combinations
of the old level and the current MIDI value.
[Effect laws](../../reference/checked-effects.md#effect-laws) ·
[Law-checked delay](https://github.com/neume-lang/neume/blob/main/examples/small/effects/law_checked_delay.neu)

[Effect families](../../reference/effect-families.md) · [Effect monad](../effect-monad.md) · @plotkin2003algebraic
