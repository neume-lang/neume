# Ergonomic syntax and the explicit core

## In plain terms

Declare the instrument and its role directly when using the built-in synth.

```neume
percussion tabla = kit :default
voice theka on tabla = punctuation(:theka_teental)
```

The compiler lowers this declaration to routing, event patterns, and
transform applications. Run `neume expand` to inspect the lowered forms.

## Compression should preserve meaning

These forms express common musical relationships directly in source.

- `percussion` removes a magic drum channel;
- an inline `with synth` target removes a name that nothing else uses;
- a `pattern` block makes existing bar boundaries visible;
- `punctuation` removes an empty placeholder from a source generator;
- named arguments remove the need to memorize numeric positions;
- `^degree` removes manual conversion between a modal frame and pitch
  coordinates;
- a role family removes repeated projections while retaining the registered
  scheme;
- root-seed inference removes duplicated seed literals while retaining
  reproducibility.

`punctuation(:theka_teental)` keeps a reference to the registered
punctuation. `voices from ... using roles` compiles the registered role
transforms. A copy of the emitted events can sound the same while losing
both references.

## Surface-to-core relationships

| Surface | Core responsibility retained |
| --- | --- |
| `instrument x = synth :p` | named built-in synth target |
| `percussion x = kit :p` | built-in drum target and unpitched classification |
| `voice x with synth :p = e` | private target plus ordinary routed voice |
| `pattern` bar block | sequential composition of one-bar mini patterns |
| `punctuation(:p)` | registered punctuation realized over the active span |
| `hits([...])` | finite onset carrier plus realization parameters |
| `^n` | coordinate lookup in the active frame and tuning |
| `voices from e using roles :s` | one source binding plus registered role projections |
| omitted child seed | deterministic derivation from root seed and source path |

Scheduled behavior and registry identity are observable. Temporary names
are implementation details.

## Typed instrument and percussion targets

A routing declaration on MIDI channel 10 can select a drum kit. A pitched
transform that sees only a synth bus can still treat its notes as pitched
material.

`instrument` and `percussion` let analysis and scheduling classify the voice
before backend selection. Lowering can still choose a MIDI channel. Use
`bus` for external or manually configured destinations.

## Bar boundaries in pattern blocks

Whitespace separates tokens in a mini string. Inside a `pattern` block,
each child string spans one bar under the active meter.

The formatter can preserve each bar, diagnostics can name it, and source
selection or history tools can address it by the block structure.

## Why degrees depend on context

`^3` selects the third coordinate of the active modal frame. The root and
tuning determine its pitch, so Rast and Yaman can produce different
intervals or directional material.

Use an absolute pitch atom when the score calls for a fixed pitch.

## Root and local seeds

Two copies of `mode_walk(..., 19)` can produce correlated streams. With
`@seed`, each stochastic operation derives a seed from the root and its
stable composition path.

Rearranging the program can change a path-derived stream. Give the call a
local `seed=` when its stream must survive that kind of refactoring.

## Formatting, linting, and expansion have different jobs

`fmt` normalizes presentation without changing the abstraction level. It
preserves `instrument`, `pattern`, and role families.

`lint` can fix a redundant default or a duplicate frame projection. It
requires an explicit choice of tradition when the source provides only
an event list.

`expand` prints the lowered core for inspection and debugging. Keep the
concise forms in the source file.

## Retaining references when editing

When shortening a score, retain the references that specify its cycle,
role scheme, modal frame, and routing. Those references carry meaning
beyond the events in a single render.
