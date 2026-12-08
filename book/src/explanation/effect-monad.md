# Effect terms and handlers

`Term<R>` records a sequential computation. A `Handler` interprets each
effect, such as a schedule request, transform, schema operation, or random
draw.

The term is *free-monad-shaped*, with a recursive `bind`. Bounded property
tests compare deterministic observations for all three monad laws. The
finite-carrier checker `neume_cat::laws::check_monad_model` requires
structural equality, which function-valued continuations lack.

## The nine effect families

`EffectFamily` currently contains:

| Family | Responsibility |
| --- | --- |
| `sched` | Scheduling operations |
| `transform` | Typed transform-registry dispatch |
| `bridge` | Recipe translation |
| `schema` | Schema production |
| `kernel` | Improv-kernel state and control |
| `recipe` | Recipe lookup |
| `bus` | Bus routing |
| `param` | Constant and time-varying parameters |
| `rand` | Reproducible random draws |

Each `Effect` carries one family tag, a string operation kind, and an opaque
`ModelValue` payload. The effect theory exposes one generic operation per
family; it does not contain the monad laws.

## Term and bind

The implementation in
[`crates/neume-effect/src/term.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-effect/src/term.rs)
is:

```rust,ignore
pub enum Term<R> {
    Pure(R),
    Impure {
        effect: Effect,
        continuation: Box<dyn FnOnce(ModelValue) -> Term<R> + Send>,
    },
}
```

`Pure` contains a completed value. `Impure` contains the next effect and a
continuation that receives its result. `bind` either calls the supplied
continuation immediately for `Pure`, or recursively composes it after the
stored continuation for `Impure`.

## Handler chains

`run` repeatedly:

1. returns the value in `Pure`;
2. gives an `Impure` effect to the active handler;
3. feeds the resulting `ModelValue` to the continuation; and
4. continues with the resulting term.

Handlers distinguish an unhandled effect from a failed effect. A left-biased
chain delegates only the former to its fallback. This is why families can be
implemented independently and assembled for a particular evaluator.

Generated bounded tests establish:

- multi-family terms dispatch to the expected handlers;
- unhandled effects fall through while execution failures remain terminal;
- `NeverHandler` behaves as an observable two-sided identity; and
- regrouping handler chains preserves their complete observable trace and
  result.

These tests support the handler-composition API. They do not define typed
objects and morphisms for a category of handlers.

## Monad-law boundary

For a concrete monad, the intended laws are:

```text
pure(x).bind(k) = k(x)

m.bind(pure) = m

m.bind(f).bind(g)
  = m.bind(x -> f(x).bind(g))
```

The observational law suite generates bounded multi-effect programs and
continuations over all nine families. For each side of a law, a deterministic
script supplies the same responses; equality compares the ordered
effect/response trace and final result, with failure distinct from unhandled.
It checks left identity, right identity, and associativity with 256 generated
cases per property.

The tests cover those bounded observations. Terms with arbitrary host
functions are outside the tested fragment.

## Trade-offs

The handler split provides replaceability and test isolation. It also carries
an untyped payload boundary and only sequential composition. Parallel effects,
cross-family equations, and typed operation results require additional
structure.

## See also

- [Reference: effect families](../reference/effect-families.md)
- [Formal effect semantics](./semantics/07-effects.md)
- [Theory-indexed musical structure](./generalized-musical-structure.md)
