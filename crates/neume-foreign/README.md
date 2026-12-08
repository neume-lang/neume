# neume-foreign

`neume-foreign` translates supported musical structure between `.neu` and
other languages. It also supplies editable foreign views of a Neume program.

> **Status:** Neume is prerelease. Bridge protocols may change without
> compatibility layers.

## Purpose

The *score route* parses a passage in LilyPond and writes its representable
structure in ABC. The result reports which details the target represents
and retains the rest as route data. Patterns, tuning, and automation
have their own routes.

## Highlights

- Real tree-sitter parsing through Panproto's parser registry.
- Foreign schemas, bridge evidence, and bounded round-trip corpora.
- Separate downstream parse and execution claims with pinned runner and
  artifact provenance when a real external check exists.
- Native executable output for the shared linear-pattern subset in Lilypond,
  ABC, SuperCollider, Csound, and Tidal.
- Content-free voice identity carriers and one-line program-complement
  carriers that never own musical bodies.
- Explicit `UnencodableComplement` errors when a voice body lacks native
  target behavior or a complement cannot be carried safely.
- Stateful TidalMini projection with a typed complement and explicit
  standalone-loss warnings.
- Typed structural lenses for MusicXML, SMF, and Scala, with notation limits
  reported separately from implementation losses.
- Retained tree-sitter state for foreign editor buffers, with bounded local
  span projection updates and a complete schema-walker fallback.
- Source-span extraction for live playback highlighting.

## Use

Choose an explicit capability when the source and target have more than one
route. For instance, the command below calls for a score translation.

```console
neume convert --from lilypond --to abc --capability score score.ly
```

For a working source passage and an example of projecting an edit back,
see the LilyPond and ABC codec tests. The book also starts with a short
Neume phrase and follows it through separate score, pattern, and transform
routes.
[Score codec tests](tests/score_route_lilypond_abc.rs) ·
[Translate a phrase](../../book/src/tutorials/04-language-views.md)

## Boundaries

The grammar can parse forms whose meaning a given route cannot carry.
If the target cannot express a voice body or accept the needed complement,
the route reports the loss or rejects the translation. A check in the
external program is separate from successful emission of target source.
See the evidence for the language pair you intend to run.
[Route evidence](src/evidence.rs)

## Documentation

See [Foreign-language bridges](../../book/src/reference/foreign-languages.md)
and [Foreign bridges as lenses](../../book/src/explanation/foreign-bridges.md).

[MIT license](../../LICENSE)
