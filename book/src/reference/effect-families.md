# Effect families

For operations and handlers written directly in a score, see
[checked effect rows and handlers](checked-effects.md).

The evaluator represents effects in nine families. A computation is a
`Term` in the form of a free monad. One or more `Handler` implementations
interpret each family, and an unhandled effect passes to the next handler.
[Effect crate](https://github.com/neume-lang/neume/tree/main/crates/neume-effect) ·
[Effect terms and handler verification](../explanation/semantics/07-effects.md)

## The nine families

`EffectFamily` (`crates/neume-effect/src/effect.rs`) has nine variants:

| Family | Tag | Role |
| --- | --- | --- |
| `Sched` | `sched` | Schedule operations (advance tick, emit event, materialise a program's schedule) |
| `Transform` | `transform` | Transform application via the registry |
| `Bridge` | `bridge` | Recipe-bridge / foreign-DSL compilation via the registry |
| `Schema` | `schema` | Denote-to-schema emission (panproto Schema construction) |
| `Kernel` | `kernel` | Improv kernel evaluation (free-monad bookkeeping) |
| `Recipe` | `recipe` | Recipe-registry lookup |
| `Bus` | `bus` | Bus routing |
| `Param` | `param` | Parameter automation over tick ranges |
| `Rand` | `rand` | Reproducible random draws |

`EffectFamily::all()` returns these nine in canonical order (`[Self; 9]`), and each variant's `tag()` is the lowercase string above.

Each family is a sort in the `Effect` theory. `effect_theory()` builds a
`Theory` with ten sorts (one `Result` sort plus one per family) and nine
`perform_*` operations, one per family:

```text
sort Result
sort Sched   op perform_sched  : Sched  -> Result
sort Transform op perform_transform : Transform -> Result
sort Bridge  op perform_bridge : Bridge -> Result
sort Schema  op perform_schema : Schema -> Result
sort Kernel  op perform_kernel : Kernel -> Result
sort Recipe  op perform_recipe : Recipe -> Result
sort Bus     op perform_bus    : Bus    -> Result
sort Param   op perform_param  : Param  -> Result
sort Rand    op perform_rand   : Rand   -> Result
```

The effect signature declares data and has no axioms. Unit tests cover
some laws for `Term`. The generic bounded Kleisli checker in
`neume_cat::theories::monad` currently runs without a `Term` registration.

## The `Effect` value

An `Effect` (`effect.rs`) is a three-field struct:

```rust,ignore
pub struct Effect {
    pub family: EffectFamily,
    pub kind: EffectKind,          // = String
    pub args: panproto_gat::ModelValue,
}
```

`EffectKind` is a type alias for `String`. Each handler recognises the
operation names it implements and downcasts the opaque `ModelValue`
payload in `args` to the expected type.

## The term encoding

`Term<R>` (`crates/neume-effect/src/term.rs`) has the standard sequential
free-effect shape with two variants:

```text
Term<R> ::=
  | Pure(R)
  | Impure { effect: Effect,
             continuation: Box<dyn FnOnce(ModelValue) -> Term<R> + Send> }
```

`Pure(R)` is a finished computation carrying its result. `Impure { effect, continuation }` holds an effect to perform plus a continuation that, given the effect's `ModelValue` result, produces the next term. There is no separate bind node: sequencing is fused into the continuation.

`Term` provides `pure_value(r)` (monadic `return`), `perform(effect, f)` (lift an effect, mapping its `ModelValue` result through `f`), and `bind(self, k)`:

```text
bind(Pure(x), k)              = k(x)
bind(Impure(e, c), k)         = Impure(e, |v| bind(c(v), k))
```

`R` is `'static + Send`, and the continuation is `Send`, so terms move across threads.

## The `Handler` trait

A handler interprets one or more families and returns a `ModelValue` that gets fed back into the term's continuation:

```rust,ignore
pub trait Handler: Send {
    fn handle(&mut self, effect: &Effect) -> Result<ModelValue, HandlerError>;
}
```

The result type is `ModelValue`. `HandlerError` distinguishes an effect that a
handler does not own from a real interpretation failure:

```rust,ignore
pub enum HandlerError {
    Unhandled { family: EffectFamily, kind: String },
    Failed { family: EffectFamily, kind: String, reason: String },
}
```

A handler that does not support a family or kind returns `Unhandled`, allowing
a downstream handler to try it. A handler that owns the effect but cannot
interpret its arguments returns `Failed`, which a chain propagates.

`run(term, handler)` (`crates/neume-effect/src/handler.rs`) drives a `Term` to
completion: it loops, calling `handler.handle(&effect)` on each `Impure` node
and feeding the result into the continuation, until it reaches `Pure(r)`
(returned as `Ok(r)`) or the first handler error.

## Handler composition

Handlers compose by fall-through with `Chain<A, B>`, a two-field struct built by `Chain::new(first, second)`:

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:handler_composition}}
```

`Chain::handle` tries `first`; if `first` returns `HandlerError::Unhandled`,
`second` gets the effect. `Failed` propagates immediately. Nesting
`Chain::new` builds larger stacks; there is no fluent `.chain()` method.
`NeverHandler` is the tested fall-through identity on observable traces.

Two more building blocks live alongside `Chain`:

- `FamilyHandler::new(family, inner)` accepts only effects from `family` and reports the rest as unhandled, so per-family handlers can be layered into a `Chain`.
- `TracingHandler` records every effect it sees in a `Vec` and returns `Null`, a fixture for testing the `run` loop and composition.

## Production handlers and their kinds

The library handlers in `crates/neume-effect/` (`SchedHandler`,
`TransformHandler`, `BridgeHandler`, `KernelHandler`, `ParamHandler`) are
reference interpreters. The handlers the DSL actually runs a program through
live in [`crates/neume-dsl/src/handlers.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/handlers.rs).
Because `kind` is a free-form string, the authoritative list of operation
names is the set each production handler matches:

| Handler | Family | `kind` accepted |
| --- | --- | --- |
| `DslSchedHandler` | `Sched` | `schedule_program` |
| `DslTransformHandler` | `Transform` | `apply` |
| `DslBridgeHandler` | `Bridge` | `compile` |
| `DslBridgeDirectHandler` | `Bridge` | `compile_stmt` |
| `DslKernelHandler` | `Kernel` | `interpret` |
| `DslKernelDirectHandler` | `Kernel` | `interpret_direct` |
| `DslSchemaHandler` | `Schema` | `denote_program` |

Each of these reports `HandlerError::Unhandled` when its family or kind does
not match and `HandlerError::Failed` for recognized but malformed requests.
The reference `SchedHandler` recognizes `advance` and `emit`; `TransformHandler`
and `BridgeHandler` recognize `apply`; `KernelHandler` recognizes `seed` and
`next`.

## Parameter automation (`Param`)

The `Param` family sets a named parameter's value, either once (a whole-piece constant) or via a piecewise-constant `ParamAutomation` over tick ranges. `Effect::param_constant(name, value)` builds the constant form (wire payload `Str("const:<value>")`), and `Effect::param_automation(name, &automation)` builds the automation form (a JSON-encoded `ParamAutomation` in a `Str`). `ParamHandler` decodes whichever shape it receives via `as_param_constant` / `as_param_automation` and stores it under the effect's `kind` (the parameter name); `ParamAutomation::at(tick)` then yields the active value per audio block, holding the last value outside any segment. See [`crates/neume-effect/src/param.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-effect/src/param.rs). The DSL surface is `param HOST.PARAM = <expr>` where `<expr>` is a constant, an `lfo` / `env` / `cc` modulator, an `arc` curve, or a list of time-ranged segments.

## See also

- [Explanation: effect monad](../explanation/semantics/07-effects.md)
- Implementation: [`crates/neume-effect/`](https://github.com/neume-lang/neume/tree/main/crates/neume-effect).
- [Reference: declarations](./declarations.md) for the `param` and `mod` forms that surface effects.
