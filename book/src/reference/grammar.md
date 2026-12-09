# Grammar

A newline separates statements. Indentation groups statements inside a
block. See the tree-sitter grammar for the exact `.neu` productions.
[`grammar.js`](https://github.com/neume-lang/neume/blob/main/crates/neume-grammar/grammar.js)

## Lexical conventions

- **Whitespace**: spaces and tabs are non-significant *except* the indent / dedent at the start of a line, which the external scanner emits as `_indent` / `_dedent` tokens. Newlines are significant; the scanner emits `_newline` between statements.
- **Comments**: `# rest of line` is a line comment. `/* ... */` is a block comment. Both are in the parser's `extras` so they are absorbed wherever whitespace would be.
- **Strings**: single-quoted (`'text'`) or double-quoted (`"text"`). Double-quoted strings inside `voice ... = "..."` and similar contexts are the mini-notation surface.
- **Identifiers**: ASCII letter or underscore, followed by ASCII letters, digits, underscores. Sigils on directive names (`@bpm`, `@meter`, etc.) are part of the directive token, not separate.
- **Numbers**: integers (`120`, `-3`), floats (`0.5`, `2.2`), fractions (`4/4`), pitch atoms (`c5`, `Bb-1`, `g#3`).
- **Symbols**: `:name` (a keyword-like symbol, used for things like `:breathe`, `:swell`).

## Top-level statements

The `_statement` rule groups declarations and directives by their opening syntax.

```text
directive | click_decl | count_in_decl | theory_decl | bus_decl | instrument_decl | voice_decl
| section_decl | loop_decl | let_decl | import_decl | export_decl | mod_decl
| send_decl | send_route | group_decl | param_mapping_decl | scene_decl
| device_decl | cue_decl | on_cue_decl | constraint_decl | album_decl
| tempo_event | input_decl | route_decl | midi_clock_decl
| improv_decl | transform_decl | role_voices_decl | module_decl | macro_decl | mapping_decl
| surface_decl | zoom_block | hook_decl | record_decl | use_decl
| type_signature_decl | value_decl | module_signature | module_application
| effect_decl | effect_law_decl | handler_law_check | lens_law_check
| performance_macro | performance_route
```

Each is documented in [Reference: declarations](./declarations.md) and [Reference: directives](./directives.md).

## Directives

```text
@bpm | @key | @scale | @tuning | @meter | @swing | @root | @title | @composer | @album | @ppq | @bars
```

Plus `@click on | off [KWARGS]`, `@count-in N bars`, `@midi-clock master | slave on 'PORT' | ...`, `@on_load`, `@on_save`, `@on_export`, `@on_compile` (the hook directives, which take an indented body).

## Buses and targets

A `bus_decl` is one of two forms:

```text
bus NAME [@ KEY=VAL,...] : <target>
bus NAME = EXPR
```

The first form binds the bus to a *target* (where audio / MIDI / OSC events flow). Targets:

```text
device 'PROFILE'              -- external device profile
osc    'ADDR'                  -- OSC out
cv     PIN                     -- CV out
midi   'PORT'                  -- external MIDI port
synth  ['PRESET']              -- built-in synth, optional preset
vst3   'PATH' [plugin 'CLS'] [preset 'NAME']
clap   'PATH' [plugin 'CLS'] [preset 'NAME']
```

The second form (`bus NAME = EXPR`) retains a projection expression. In the
current runtime, the new bus inherits the first resolved source bus route.
Use an insert, send, or group for a working effects chain.
[Projection form](bus-targets.md#projection-form)

Declare built-in instruments by type and give preset names as symbols.

```text
instrument NAME = synth [:PRESET]
percussion NAME = kit [:PRESET]
percussion NAME = kit { STROKE: :DRUM_PRESET, ... }
```

Use `bus` for external targets, explicit channel pinning, and route aliases.
Use `instrument` or `percussion` for the normal built-in cases.

## Voices and role families

```text
voice NAME on BUS = EXPR
voice NAME with synth [:PRESET] = EXPR
voice NAME with kit [:PRESET] = EXPR
```

The `with` form creates a private target for a voice that does not need to be
shared. When several voices project complementary roles from one source, the
role-family form preserves that relationship directly:

```text
voices from EXPR using roles :SCHEME
  role :ROLE [as VOICE] on BUS
  ...
```

`EXPR` is the pattern expression: a mini-notation literal, a `let`-bound reference, an arithmetic / pipe / sequence / stack / call combinator chain, or any combination.

## Sections

```text
section 'NAME' bars LO..HI [voices SELECTOR] [strategy ID] [scene ID] [intensity EXPR] [theory ID : EXPR] [click on|off]
section 'NAME' cycles LO..HI [voices SELECTOR] [...]
section 'NAME' gongans LO..HI [voices SELECTOR] [...]
section 'NAME' free [voices SELECTOR] [...]
```

`SELECTOR` is `all` or `[ID, ID, ...]`. `cycles` and `gongans` are alternative bar-range types for non-Western cyclic and Indonesian gongan-based time grids.

## Expression grammar

In order of decreasing precedence:

| Tier | Operators / forms |
| --- | --- |
| 14 | function call `f(a, kw=v, ...)`, field `a.b`, index `a[i]` |
| 13 | unary `-`, `!` |
| 12 | `*`, `/` |
| 11 | `+`, `-` |
| 10 | `<`, `<=`, `>`, `>=` |
| 9 | `==`, `!=` |
| 8 | `&&` |
| 7 | `\|\|` (pattern stack) / boolean OR (other contexts) |
| 6 | `>>` (sequential composition) |
| 5 | `\|>` (pipe / transform application) |
| 14 | `bind` (the `let`/`do` binding, `at` selector) |

Atoms:

```text
INTEGER | FLOAT | STRING | MINI_STRING | PITCH_ATOM | FRACTION | IDENT | QUALIFIED_IDENT
SYMBOL    -- :name
LIST_LITERAL    -- [a, b, c]
TUPLE_LITERAL   -- (a, b, c)
PAREN           -- (e)
RECORD_LITERAL  -- { k=v, ... } or Name { k=v, ... }
HOLE            -- ?name or (?name: Type)
LAMBDA          -- fn (name: Type, ...) => EXPR
VARIANT         -- variant :tag or variant :tag(EXPR)
```

Plus the structured expression forms:

```text
pattern [
  "one bar"
  "one more bar"
]
if EXPR then EXPR else EXPR
let IDENT = EXPR in EXPR
let {FIELD, FIELD = PAT, ...} = EXPR in EXPR
let (PAT, PAT, ...) = EXPR in EXPR
match EXPR with
  pat [if EXPR] -> body
  ...
do
  let IDENT = EXPR
  yield EXPR
  ...
quote QID into TRANSFORM
EXPR at <zoom-selector>
perform op(args)
branch :tag EXPR
commit :tag
arc [VALUE, ...] curve :sym
automate :curve from EXPR to EXPR over EXPR UNIT
loop forever EXPR
cycle EXPR
weighted_choice [EXPR, EXPR, ...]
```

The brackets in `pat [if EXPR]` denote an optional guard. The `if` keyword
already appears in conditional expressions.

Write a value hole as `?name` or `(?name: Type)`. An anonymous record is
`{field=EXPR, ...}`. A record type uses `{field: Type, ...}` and may end
its fields with `| row`. Typed modules use `signature NAME where`,
`module NAME : SIGNATURE where`, and `module NAME = FUNCTOR(ARGUMENT)`.
A functor adds parameters to the module header, as in
`module NAME(ARG : INPUT) : OUTPUT where`.
Use `<tag, other: Type | row>` for a variant type. Match a payload-free
tag with `:tag` and a payload with `:other(PAT)`. Call a returned
function as `make(value)(argument)`.
[Checked effect rows and handlers](checked-effects.md) document `effect`
declarations, `!{... | rest}` rows, qualified `perform` requests, and
`handler(...)` clauses that use `resume(value)`. An expression can introduce
a fresh effect with `with instance NAME : INTERFACE in EXPR` or place local
`let` bindings and a result expression in an indented block after `in`.
Use `NAME: Instance[INTERFACE]` on a function parameter to accept an instance
from the caller. `compose_handlers(OUTER, INNER)` uses ordinary call syntax.
`mask(INSTANCE, EXPR)` also uses call syntax and passes matching requests in
the expression to the next handler layer.
An operation can accept a function with a closed row, as in
`effect preview.local(Integer, Function[Integer] !{dial}): Integer using shifted`.
The optional `using` clause links a top-level elaborator.
`foreign_handler(INSTANCE, 'provider', 'handler')` uses ordinary call syntax.
The two quoted keys select an attachment supplied by the application.
Write `effect law INSTANCE.NAME = LEFT == RIGHT` to name two observation
functions. `check law INSTANCE.NAME using HANDLER over [DOMAINS]` tests a
handler or factory on finite lists or integer ranges during preparation.
Use `route INPUT cc NUMBER -> scene ['A', 'B'] using MAPPING` to select
named sections or loops through a prepared CC map.
[Effect laws](checked-effects.md#effect-laws) · [Scene banks](declarations.md#input--route-midi-input)

`macro NAME using STEP [over [STATES]]` declares a typed performance
macro. Bind it using an indented `route INPUT -> macro NAME where` block.
Lines use `cc N [channel K] -> :gesture` and `lane -> TARGET`, where the
target is a parameter or a named scene bank.
Append `on downbeat` to a MIDI gesture line to sample it at bar starts.
Use `route audio -> macro NAME where` with
`cv CHANNEL from LOW to HIGH -> :gesture on downbeat` for calibrated CV.
[Typed performance macros](declarations.md#typed-performance-macros)

Use `Lens[Whole, Part]` for a reusable typed focus.
`check lens NAME over [WHOLES, REPLACEMENTS]` checks all three lens laws
during preparation. [Compositional lenses](compositional-lenses.md)

[Typed definitions](typed-definitions.md)

Each string in a `pattern` block represents one bar. A standalone
`"..."` string is also one bar. Both use the same mini-notation grammar.
[Mini-notation](./mini-notation.md)

## External scanner

Three tokens are emitted by the C scanner at [`crates/neume-grammar/src/scanner.c`](https://github.com/neume-lang/neume/blob/main/crates/neume-grammar/src/scanner.c):

- `_newline`: the end of a statement. Significant.
- `_indent`: the start of an indented block (used by `record_decl`, `module_decl`, hook bodies, etc.).
- `_dedent`: the end of an indented block.

The scanner runs a stack of indent levels and emits `_indent` / `_dedent` on transitions. Layout matters at compound-statement boundaries; otherwise horizontal whitespace is transparent.

## Reserved keywords

Keyword tokens that the lexer reserves (cannot be used as ordinary identifiers):

```text
bus instrument percussion kit voice voices from using roles as section loop let import export module record where
extends exports theory device send group submix scene constraint
album improv kernel transform cue on cycle forever weighted_choice
quote into at perform branch commit arc curve automate from to over
free cycles gongans bars voices all click strategy intensity
synth vst3 clap midi osc cv device plugin preset path channel
note cc launch command scene track
mute unmute solo set
do yield if then else match with rest
mod lfo env follow
input route handler complement
true false
```

If you need to use one of these as an identifier (for instance, a voice named `match`), wrap in quotes; the grammar permits string literals as identifiers in many positions.

## See also

- [Reference: directives](./directives.md)
- [Reference: declarations](./declarations.md)
- [Reference: expressions](./expressions.md)
- [Reference: mini-notation](./mini-notation.md)
- [Reference: composition operators](./composition-operators.md)
- Authoritative source: [`crates/neume-grammar/grammar.js`](https://github.com/neume-lang/neume/blob/main/crates/neume-grammar/grammar.js)
