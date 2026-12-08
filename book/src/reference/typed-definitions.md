# Typed definitions

A voice can use a pattern written in place or call a function that builds
one. Typed definitions let you name the parts of that function you plan
to reuse, such as a repeat count or an interval. Neume evaluates these
definitions while it prepares the score.
[Compositional lenses](compositional-lenses.md)

## Typed holes

Write `?name` where you want to finish a definition later. Neume takes
the goal type from a declared result, a typed argument, a record field,
or a score position such as a voice body or the count in `scan`. If
the position supplies no type, write `(?name: Type)`.

```neume
{{#include ../../../examples/drafts/typed-holes.neu}}
```

Copy the draft and inspect the two goals.

~~~console
cp examples/drafts/typed-holes.neu first-entrance.neu
neume check --types first-entrance.neu
~~~

`?count` has goal `Integer`. The report lists `suggested` in scope with
that type. Replace `?count` with `suggested`, then replace the voice's
`?motif` with `"^1 ^2" |> scan(copies, transpose(0))`. The pattern
starts on the tonic and rises to the second degree. With the supplied
count it repeats for four bars at the written pitches.

~~~console
neume check --types first-entrance.neu
neume play first-entrance.neu --no-loop --output first-entrance.wav --seconds 8
~~~

In an LSP client, hover over a hole to see its goal. A quick fix can
insert an in-scope name of the matching type. Fill every typed hole
before preparing or exporting the score. A failed preparation leaves
the previous revision sounding. The musical solver handles holes
written inside mini-notation strings.
[Typed musical search](./generative-surfaces.md)

## Record rows

A record literal supplies its fields by name. In a function parameter,
`{copies: Integer}` requires exactly that field. Adding `| rest`
accepts additional fields and keeps their types for that call.

```neume
copies_of(settings: {copies: Integer | rest}) = settings.copies
one_more(settings: {copies: Integer | rest}) = update(settings, copies=settings.copies + 1)
opening = one_more({copies=2, label='entrance'})
closing = one_more({copies=4, accent=:strong})
```

`opening.label` is still a string and `closing.accent` is still a symbol.
`update` replaces known fields at their declared types and carries the
other fields into its result. Each call instantiates its row. When two
parameters share a row variable, their extra labels and field types
must agree. The checker reads fields by name and reports duplicate or
undeclared labels. Use lowercase field names such as `copies` and
`entrance_note` for records that feed the scheduler.

## Module signatures

A signature lists the members that a typed module makes public.
`Function[Input, Output]` describes a function member. For a function
with several parameters, the last type argument is the result.

```neume
signature SetLength where
    copies : Integer
    add_break : Function[Integer, Integer]

module Rehearsal : SetLength where
    short_set = 2
    copies = short_set
    add_break(n: Integer) = n + 2
```

The two signature members are available as `Rehearsal.copies` and
`Rehearsal.add_break`. The module uses `short_set` internally. A
signature member has a closed type. A module may use functions with open
rows internally and return concrete records through its signature.
Signatures and modules use the file import resolver. If an imported
file lists exports, include the signatures and typed modules the
importer needs.

## Functors

A module with signature-typed parameters is a functor. It is checked
against the interfaces of those parameters, even when the score
never applies it.

```neume
module Extend(Source : SetLength) : SetLength where
    copies = Source.add_break(Source.copies)
    add_break(n: Integer) = Source.add_break(n)

module Tonight = Extend(Rehearsal)
```

`Extend` sees the public members of `SetLength`. `Tonight` has the
result signature and can supply `Tonight.copies` as a scan count. Use
closed integers, booleans, strings, and symbols as score selectors.
A scalar field of a closed record can also be a selector, as in
`Tonight.settings.copies`.

Put typed modules and their applications at the top level. Their bodies
contain pure typed definitions and optional type annotations. Neume
checks applications against the parameter signatures before producing
the concrete definitions. For ordinary grouping of voices, routes, or
scenes, use a module without a signature.
[Compose with a reusable set length](../how-to/reuse-set-length.md) ·
[Module declarations](./declarations.md#import--export--module)

[Checked effect rows and handlers](checked-effects.md) describe named
requests in typed functions.

## First-class functions

A function value can be passed as an argument, stored in a record, or returned
by another function. Write `fn (argument: Type) => body`. A lambda can omit a
parameter type when its position supplies a `Function[Input, Output]` type.

```neume
@root 'C4'
@scale :major

raise_by(semitones: Integer) = fn (phrase: Pattern) => phrase |> transpose(semitones)
play_with(phrase: Pattern, shape: Function[Pattern, Pattern]) = shape(phrase)
answer = raise_by(7)
voice lead on default = play_with("^1 ^2", answer)
```

`answer` captures the value `7` at its construction. You can call a
function returned by another call with `raise_by(7)("^1 ^2")`. A named
function accepts positional arguments. For a stored function, use its field
as the callee, as in `settings.answer(phrase)`.

Neume reduces function calls when it prepares the score. A double-quoted
phrase in a `Pattern` position uses the consuming voice's musical context.
To give a phrase its own typed name, write `motif : Pattern` above the
definition. A built-in call such as `transpose(2)` has type
`Transform[Pattern, Pattern]` in a typed definition. Pass it as a positional
value or use its name on the right side of a pipe. Typed transform values
take positional settings and use the existing registry's argument checks.
Use `>>` to make one transform from two in order.

## Destructuring

Use `let PATTERN = value in expression` inside a definition to bind several
names at once. A record label on its own binds to the same name. Use
`label = pattern` to rename it or unpack a nested value.

```neume
copies_of(settings: {copies: Integer | rest}) = let {copies = n} = settings in n
pair_sum(pair: Tuple[Integer, Integer]) = let (first, second) = pair in first + second
```

Record patterns pick fields by label in any order and accept extra
fields. Tuple patterns have the same number of elements as their value.
Use `_` to ignore an element. Put a pattern that might fail in a
`match` arm. Its names are in scope in that arm's guard and body.

## Extensible variants

A variant carries one label and, optionally, a payload. In a type such as
`<straight, lift: Integer>`, `straight` carries no payload. Write
`variant :straight` to select it, or `variant :lift(7)` to carry an interval.

```neume
choose(take: <straight, lift: Integer | extra>, phrase: Pattern, handle: Function[<| extra>, Pattern, Pattern]) = match take with
    :straight -> phrase
    :lift(interval) -> phrase |> transpose(interval)
    other -> handle(other, phrase)
```

Appending `| extra` lets each caller supply more labels and give them
their own payload types. A closed match must cover every alternative,
including values a guard rejects. An open match needs an unguarded
catch-all. The name `other` in the example carries the alternatives
left after the preceding unguarded arms. The function passed as
`handle` takes that remaining row. In the worked score it takes
`:drop(interval)` and sets the distance of the bass below the motif.
[Arrange a phrase with typed choices](../how-to/arrange-typed-phrases.md)

[Finite axes, index maps, and indexed families](finite-axes.md) use these
checked values to build tables for rhythm, tuning, and phrase positions.
