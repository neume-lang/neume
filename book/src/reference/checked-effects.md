# Checked effect rows and handlers

A delay mapping can ask for a pedal position and a feedback limit.
Declare each request as an effect operation. A rehearsal handler can
supply a fixed pedal value. A live route prepares an answer for each
possible MIDI control change.
[Rehearse effect handlers with a MIDI knob](../how-to/rehearse-effect-handlers.md)

## Operations and effect rows

```neume
effect pedal.read(): Integer
effect echo.limit(Integer, Integer): Integer

feedback : Function[Integer, Integer] !{pedal, echo}
feedback(ceiling) = perform echo.limit(perform pedal.read(), ceiling)
```

An operation belongs to the instance before the dot. Declare more than one
operation for an instance by repeating that name in separate declarations.
Instances can have identical operation signatures and still have separate
handlers. Declare operations at the top level and give their parameters
and results closed types.

The closed row `!{pedal, echo}` names the instances the function can
request. A call carries the callee's row. The compiler combines the
requests from every branch, then compares the inferred set with any
annotation. Write `!{}` to require a closed computation with all its
source-declared requests handled. Omit the annotation to infer the
row. [Typed definitions](typed-definitions.md)

## Typed handlers

```neume
rehearsal : Function[Integer, Integer] !{pedal}
rehearsal(ceiling) = handle(echo, feedback(ceiling), limit=fn(value, max) => if value > max then max else value)

delay_cc : Function[Integer, Integer] !{}
delay_cc(cc) = handle(pedal, rehearsal(95), read=fn() => cc)
soundcheck = handle(pedal, rehearsal(95), read=fn() => 72)
```

`handle(instance, computation, operation=fn(...) => ...)` needs one clause
for each operation on the instance. The signature supplies the clause's
parameter types when you write an inline `fn`. You can also use a named
function with the same type. The clause returns a value to the
`perform` call and the computation continues once. Its completed
result becomes the result of `handle`. The `read` clause in
`delay_cc` captures `cc`. In `soundcheck` the clause supplies 72,
which lets you try the calculation before connecting a controller.

A request goes to the closest enclosing handler for its instance. While
that clause runs, its own requests go to handlers outside it. Each later
request in the original computation sees the original handler again.
Handling `echo` removes it from the computation's row. If a clause requests
another effect, that effect becomes part of the resulting row.

A function keeps its effect row when you pass it as a function value or store
it for a later call. Playback and MIDI routes require a closed, empty row.

## Computation arguments

An effect operation can take a function with a closed effect row. Such a
function is a suspended computation. Passing it to `perform` passes the
function value. Its requests start when a clause calls it, under the
handlers installed for that call.

```neume
effect dial.read(): Integer
effect preview.local(Integer, Function[Integer] !{dial}): Integer

reading(value: Integer) = handler(dial, read=fn() => resume(value))
fixed = handler(preview, local=fn(value, work) => resume(handle(reading(value), work())))
read_dial = fn() => perform dial.read()
soundcheck = handle(fixed, perform preview.local(72, read_dial))
```

The `local` clause runs `read_dial` with a temporary reading of 72, then
resumes the original computation. An ordinary argument expression
such as `perform dial.read()` reads immediately before the request to
`preview`. The [console and monitor example](../how-to/rehearse-effect-handlers.md#audition-a-temporary-reading)
uses a callback to hear the preview and then reads the restored value.

## Elaborators

Add `using NAME` to an operation when its implementation should run where
the request is made. Every operation on that instance must name an
elaborator. Define the named function at the top level before requesting the
operation. Its parameter and result types come from the declaration. Its
inferred effect row lists the requests it still makes to surrounding handlers.

```neume
effect dial.read(): Integer
effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted

reading(value: Integer) = handler(dial, read=fn() => resume(value))
shifted(change, work) = let current = perform dial.read() in handle(reading(current + change), work())
read_dial = fn() => perform dial.read()
reading_and_preview(change: Integer) = perform preview.local(change, read_dial) + perform dial.read()
sample = handle(reading(40), reading_and_preview(8))
```

For a live value of 40, the elaborator reads 40, runs `read_dial` under a
reading of 48, and returns 48. The next `perform dial.read()` reads 40 again.
The function returns directly to the request site. Install a handler for
`dial` around it. The `preview` instance already has an implementation at
each request, so it has no runtime handler to install.

An elaborator can invoke another elaborated operation defined earlier.
The calculation uses the same preparation limits as a score function.

## Foreign handlers

Use `foreign_handler(instance, 'provider', 'handler')` to get a handler whose
implementation is installed by the application. Declare the effect operations
as usual. The provider must supply exactly those names, argument types, and
result types. Each implementation returns one value to the suspended request.

```neume
effect calibration.map(Integer, Integer, Integer): Integer
calibrate = foreign_handler(calibration, 'org.neume.midi', 'range.v1')

feedback_cc(cc: Integer) = handle(calibrate, perform calibration.map(cc, 0, 95))
route knobs cc 74 -> repeats.'feedback' using feedback_cc
```

`org.neume.midi` is supplied by the standard application. Its `range.v1`
handler maps a MIDI value from 0 to 127 into an inclusive range with nearest
integer rounding. The endpoints must be ordered and between 0 and 127. In the
[foreign delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/foreign_delay.neu),
CC 74 maps to 0 through 95 for feedback and CC 71 maps to 16 through 110 for mix.

Foreign clauses exchange portable data such as integers, strings, symbols,
tuples, lists, closed records, and closed variants. Keep computation arguments
and authored resumptions in Neume handlers. A foreign handler is a regular
handler value, so you can compose it, install it on a scoped instance, or
mask a layer around it.

The score carries the provider and handler keys. The application attaches
the implementation before preparation. Missing attachments, signature
mismatches, and invalid returned values are reported where the score uses
the handler. MIDI preparation calls the provider for the table entries, then
incoming CC messages use that table. [Runtime providers and hosts](integration-contracts.md#runtime-providers)

## Effect laws

An effect law names two functions whose results should agree when you
install a handler. A check chooses the handler and the values to try.
Put the declarations at score scope.

```neume
effect law slew.bounded_step = observed == expected_step
check law slew.bounded_step using glide over [range(0, 127), range(0, 127)]
```

In the delay score, `observed(initial, target)` pushes a new target and
reads back the handler's state. Its result contains the level before the
push and the level after it. `expected_step` calculates both levels
directly, allowing at most eight steps toward the target. The check tries
every combination of the old level and the knob value. The route uses
the same observation to update the delay and remember the next level.
[Law-checked delay](https://github.com/neume-lang/neume/blob/main/examples/small/effects/law_checked_delay.neu)

Both functions need the same closed data parameter and result types.
They can return integers, booleans, text, symbols, lists, tuples,
records, and closed variants. The functions' closed effect rows may
request the law's instance, and at least one side must request it.
Compare the observable data you care about. For stateful behavior,
include a read after the update so state reaches the result.

`using` accepts a handler, an ordered stack, or a pure factory waiting
for the first arguments of the law. `glide(initial)` receives the first
argument above. Each side starts with a fresh copy of the same installed
state for each assignment. A handler stack can forward requests to
another layer, and it must handle every remaining request. When a handler
has a fixed answer type, that type must fit the law's result.

`over` takes one finite list or inclusive integer `range(first, last)`
per argument. `over []` runs a zero-argument law once. A check covers
up to 16,384 assignments and uses a bounded reduction budget. A score
can check up to 65,536 assignments. Neume compares values structurally
and reports the first differing input and both results. Passing
`neume check FILE.neu --types --json` reports the qualified law, handler,
case count, and input domain identity under `law_checks`.

You can use the same form to check a foreign provider's behavior.
The bundled range provider is tested at adjacent MIDI values from
0 through 126. A table supplied by another application can use the
same monotonicity law on its own snapshot. Attach the provider before
preparation. [Run the external calibration example](https://github.com/neume-lang/neume/tree/main/examples/integrations/foreign-midi)

`effect law` declares a comparison. Each `check law` runs it with
the supplied handler, provider snapshot, and values before the
score can play. Use a full MIDI range when the comparison should
cover every possible controller message. [Read a failed law check](../how-to/rehearse-effect-handlers.md#check-a-mapping-before-accepting-it)

## Open effect rows

Put a tail after `|` to accept a callback's additional effects.
`with_pedal` supplies a pedal position and leaves the callback's
other requests to its caller.

```neume
with_pedal : Function[Integer, Function[Integer, Integer] !{pedal | rest}, Integer] !{| rest lacks pedal}
with_pedal(cc, phrase) = handle(pedal_at(cc), phrase(0))
```

In the callback type, `!{pedal | rest}` requires a pedal request and permits
additional instances. At each call, `rest` is the difference between that
callback's row and `{pedal}`. The outer `!{| rest lacks pedal}` returns those
remaining requests to the caller. Naming `pedal` before the bar already excludes
it from the callback's tail. Spell out `lacks pedal` when forwarding that tail
after handling `pedal` so the outer annotation matches the inferred row.
Effects supplied only through an open tail
[tunnel through local handlers](#tunneling-through-handlers). A repeated tail
must receive the same remainder at every callback argument.

Use `Function[Result]` for a callback that takes no arguments. You can
write its row as part of a parameter annotation, as in
`run(work: Function[Integer] !{| rest}) = work()`.

## Reusable handlers and resumptions

```neume
effect pedal.read(): Integer
effect echo.shape(Integer): Integer

pedal_at(cc: Integer) = handler(pedal, read=fn() => resume(cc))
cap_at(value: Integer, cap: Integer) = if value > cap then cap else value
cap_feedback(cap: Integer) = handler(echo, Integer, shape=fn(value) => cap_at(resume(value), cap))

feedback(offset: Integer) = perform echo.shape(perform pedal.read()) + offset
delay_cc(cc: Integer) = handle(cap_feedback(95), with_pedal(cc, feedback))
soundcheck = handle(cap_feedback(95), with_pedal(72, feedback))
```

`handler(instance, operation=fn(...) => ...)` builds a reusable value.
Install it with `handle(handler, computation)`. Each clause receives the
declared operation arguments. `resume(value)` supplies the declared operation
result and runs the rest of the computation through the same handler.
It returns the answer of that computation to the clause. Requests made by
the clause itself still go to outer handlers.

A handler with an inferred answer works with any computation result
type, and its clause passes the answer along as an opaque value.
Give an answer type after the instance, as in
`handler(echo, Integer, ...)`, to inspect or change that answer.
Here `cap_feedback` caps the finished feedback calculation. A clause
with a concrete answer type can return its own answer and end the
handled computation at the request. A clause can resume once by
default. The resumption belongs to that clause.

## Scoped effect instances

Use `with instance local : interface in expression` to give a computation a
fresh instance of a declared effect. The instance has the same operations as
the interface. The handler and each request target the local name.

```neume
effect pedal.read(): Integer

reading(raw: Integer) = with instance dial : pedal in handle(handler(dial, read=fn() => resume(raw)), perform dial.read())
```

A nested scope can reuse a name. Requests written outside the inner scope
still refer to the outer instance, including requests in a captured function.
Each evaluation creates a new identity, so two controls can use the same
operation interface independently.

Handle the local requests before leaving the scope. The checker also rejects
a returned handler for the local instance or a returned function whose effect
row still exposes it. Other effects can pass through the scope.

## Partial handlers and forwarding

Use `{forward=[:operation, ...]}` when a layer should handle some operations
and pass others to an enclosing handler for the same instance. Every
operation needs either a clause or an entry in the forwarding list. A
forwarded request keeps its arguments. When the outer handler resumes,
Neume reinstalls the inner layer for later requests.

```neume
effect panel.read(): Integer
effect panel.shape(Integer): Integer

cap_at(value: Integer, ceiling: Integer) = if value > ceiling then ceiling else value
layered(raw: Integer, ceiling: Integer) = with instance dial : panel in
    let source = handler(dial, read=fn() => resume(raw), shape=fn(n) => resume(n))
    let limiter = handler(dial, {forward=[:read]}, shape=fn(n) => resume(cap_at(n, ceiling)))
    handle(source, handle(limiter, perform dial.shape(perform dial.read())))
```

The limiter forwards `read` to the source layer and handles `shape` when
the computation resumes. Installing a partial handler keeps the instance
in the effect row. The outer total handler removes `dial` from that row.
[Set independent limits on two controls](../how-to/rehearse-effect-handlers.md#reuse-the-layers-for-a-second-knob)

## Instance parameters

Use `dial: Instance[panel]` on a function parameter when the caller should
choose the instance. `panel` is the declared interface. Inside the function,
`dial` works in `perform`, in `handler`, and in a callback parameter's effect
row. At each call Neume substitutes the supplied instance into the result type
and the function's effect row.

```neume
midi_source(dial: Instance[panel], raw: Integer) = handler(dial, read=fn() => resume(raw), shape=fn(n) => resume(n))
read_control(dial: Instance[panel]) = perform dial.shape(perform dial.read())
```

Pass the name of a scoped instance, an instance parameter, or the instance
named in the original effect declaration. The interface must match by name.
Two scoped instances of the same interface can use the same functions and
retain separate identities. A scoped instance still must be handled locally
if it appears in an outstanding effect, or inside the type of a returned
handler, stack, or function.

## Composing handlers

`compose_handlers(outer, inner)` builds a stack. Install it with
`handle(stack, computation)`. `inner` gets the first chance to answer each
request, as it would in `handle(outer, handle(inner, computation))`. An
enclosing layer can answer a forwarded request or an effect introduced by
an inner clause.

```neume
limit(dial: Instance[panel], ceiling: Integer) = handler(dial, {forward=[:read]}, shape=fn(n) => resume(cap_at(n, ceiling)))
control_stack(dial: Instance[panel], raw: Integer, ceiling: Integer) = compose_handlers(midi_source(dial, raw), limit(dial, ceiling))
```

Pass two or more handlers or stacks in outermost-first order, with up to 64
layers in the result. Neume checks that concrete answer types fit from one
layer to the next. The stack's operands are evaluated when it is built, and
each installation starts the layers with their original state values.

## Tunneling through handlers

A callback can name the instances its caller should handle. A request that
arrives only through an open tail passes through local handlers until a
calling computation knows the instance. Neume sets up that routing from
the callback's effect row. Arguments are evaluated in the calling
computation before the callback runs.

```neume
effect panel.read(): Integer

reading(n: Integer) = handler(panel, read=fn() => resume(n))
preview(work: Function[Integer] !{| rest}) = handle(reading(10), perform panel.read() + work())
hardware = fn() => perform panel.read()
sample = handle(reading(30), preview(hardware))
```

The direct read receives `10`. The callback's read passes through the
preview handler and receives `30` from the outer handler, giving `40`.
With `work: Function[Integer] !{panel | rest}`, both reads go to the
preview handler. Listing `panel` before the bar excludes it from
`rest`. When a function forwards that tail after handling `panel`,
write `lacks panel` on the forwarded row.

## Masking a layer

`mask(instance, computation)` sends each named request for that instance
past the nearest matching handler. Nest masks to skip more layers. Each
mask counts matching layers, including partial handlers, and leaves
requests for other instances alone. The effect row carries the masked
request until enough matching layers have been skipped and an outer
handler answers it.

```neume
layers = compose_handlers(reading(30), reading(10))
sample = handle(layers, perform panel.read() + mask(panel, perform panel.read()))
```

The direct read uses the inner layer. The masked read uses the
outer one. The mask needs a known row for its instance. When the
computation calls an open callback, name the instance explicitly in
the callback row or use `lacks` to exclude it from the tail. Requests
left entirely in the tail use tunneling.
[Compare a direct, masked, and tunneled read](../how-to/rehearse-effect-handlers.md#read-a-live-value-through-a-preview)

## Handler state

Give `handler` an anonymous settings record with `state=initial`. Each
clause receives the current state as its first parameter, followed by its
operation arguments. The state can be a closed data value such as an integer,
tuple, or record. The handler starts from its initial value at each installation.

```neume
effect level.set(Integer): Integer
effect level.read(): Integer

level_at(initial: Integer) = handler(level, {state=initial}, set=fn(held, next) => resume(held, next), read=fn(held) => resume(held))
levels(n: Integer) = let before = perform level.set(n) in (before, perform level.read())
check_level = handle(level_at(4), levels(9))
```

`check_level` evaluates to `(4, 9)`. The first argument of `resume` answers the
current request. Its optional second argument sets the state for subsequent
requests in the resumed computation. Omitting the second argument keeps the
current state.

## Multi-shot resumptions

Set `resumes=2` to call a continuation twice from the same clause. Each
resumption gets its own branch of the computation. In this example the
branches choose different intervals and install different offsets. The
clause layers the returned patterns with `||`.

```neume
effect variation.pick(): Integer
effect variation.offset(): Integer

duet = handler(variation, Pattern, {state=0, resumes=2}, pick=fn(base) => resume(0, base + 2) || resume(7, base - 2), offset=fn(base) => resume(base))
notes(octave: Integer) = let interval = perform variation.pick() in let offset = perform variation.offset() in "C4 ~ E4 G4" |> transpose(octave + interval + offset)

voice answer on bells = handle(duet, notes(0))
```

The two phrases are transposed by two and five semitones. Each branch
reads its own offset. Using `>>` in the clause instead of `||` plays them
in sequence. [Branching phrase score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/branching_phrase.neu)

Write a literal limit from 0 through 16. It applies to each invocation
of a clause. A limit of 0 allows a clause to return an answer immediately.
Neume checks the written paths and enforces the limit during score
preparation, including when a resumed branch invokes more handlers.
Nested branching shares the preparation budget for its whole computation.

## MIDI controls for sound effects

```neume
input knobs : midi 'IAC Driver Bus 1'
route knobs cc 74 -> repeats.'feedback' using delay_cc
```

For a stateless mapping, `using` takes an `Integer -> Integer` function. Input and output
are raw MIDI values from 0 through 127. Neume checks the function against all
128 inputs on load. The route then looks up the result for each matching event
and scales it to the target parameter's own range.

In this case, CC 74 controls the delay's feedback up to 95/127 of its range.
Replace `'IAC Driver Bus 1'` with a port from `neume midi list-inputs`. Run the
[open-row delay example](https://github.com/neume-lang/neume/blob/main/examples/small/effects/open_delay.neu)
for a synth phrase routed through a built-in delay. You can rehearse with the
delay's initial feedback before connecting the controller. For a direct
knob-to-parameter connection, write the route without a `using` clause.

```console
neume play examples/small/effects/open_delay.neu --audio-profile studio.toml
```

## Remember state between controller messages

A two-argument `using` function reads `(state, input)` and returns
`(output, next_state)`. Each value is a seven-bit integer. Neume checks all
16,384 pairs on load and prepares their outputs and next states. Each route
starts at state 0 when the session loads. It advances only when a matching
controller message is queued for its target parameter.

In the stateful delay score, `glide` starts from the route's remembered
level. Its first clause moves toward the requested feedback by at most eight
steps. Its second clause reads the new level. Returning that level in both
tuple positions sends it to the delay and remembers it for the next message.
[Stateful delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/stateful_delay.neu)

```neume
slew_cc(previous: Integer, input: Integer) = handle(glide(previous), next_feedback(input))
route knobs cc 74 -> repeats.'feedback' using slew_cc
```

For two knobs on the same delay, use the [layered delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/layered_delay.neu).
CC 74 controls feedback and CC 71 controls mix. Both routes use `control_stack`
with their own instance, controller value, and ceiling. Neume prepares the
two lookup tables when the score loads.

```neume
feedback_cc(cc: Integer) = with instance feedback : panel in
    let layers = control_stack(feedback, cc, 95)
    handle(layers, read_control(feedback))
mix_cc(cc: Integer) = with instance mix_dial : panel in
    let layers = control_stack(mix_dial, cc, 110)
    handle(layers, read_control(mix_dial))

route knobs cc 74 -> repeats.'feedback' using feedback_cc
route knobs cc 71 -> repeats.'mix' using mix_cc
```

Try the [masked delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/masked_delay.neu)
for two nested stacks. The preview stack reads the meter from its inner
layer and masks that layer to read the offset. The open callback tunnels
through both preview layers to get the actual MIDI value. The outer stack
then caps the result. CC 74 adds 8 before capping feedback at 95. CC 71 adds
16 before capping mix at 110. Both routes use prepared lookup tables.

The [temporary override score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/override_delay.neu)
uses an elaborator to preview a different controller value. After the preview
returns, the mapping reads the original value again and limits the preview to
12 steps above it. At CC value 40, feedback receives 48 and mix receives 52.
The score prepares both lookup tables before playback. See
[how hosts receive the result](integration-contracts.md#checked-effects-across-hosts).

[External MIDI input](../how-to/route-midi-in.md) · [DSP effects](dsp-effects.md)
