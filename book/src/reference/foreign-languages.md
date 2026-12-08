# Foreign-language translation reference

Choose the route by the material you want to translate. The score route
carries a finite composition. The pattern route carries a repeating cycle.
Each route specifies which fields it can represent and what it reports
when the target cannot express a field. [Translate by semantic capability](../tutorials/04-language-views.md)

## Public document API

The application-facing entry types live in `neume_foreign::routes`:

```rust,ignore
pub struct ForeignDocument {
    pub language: Language,
    pub source: ScoreSource,
}

pub enum ScoreSource {
    Text(String),
    Binary(Vec<u8>),
}

pub enum RouteCapability {
    Score,
    Pattern,
    Transform,
    Tuning,
    Harmony,
    Routing,
    Automation,
}
```

Use `ForeignDocument::text` for Neume, LilyPond, ABC, SuperCollider, Csound,
Tidal Mini, Tidal, MusicXML, and SCL. Use `ForeignDocument::binary` for SMF.
`RoutedDocument::source` preserves whether the source is text or bytes.

Route selection functions are:

```rust,ignore
available_document_routes(document, policy) -> Vec<RouteDescriptor>
available_document_targets(document, policy) -> Vec<Language>
translate_document(document, target, policy) -> Result<RoutedDocument, ScoreRouteError>
translate_with_capability(document, target, capability, policy)
    -> Result<RoutedDocument, ScoreRouteError>
translate_routed_document(document, target, policy)
    -> Result<RoutedDocument, ScoreRouteError>
```

`translate_document` succeeds only when exactly one capability constructs the
requested target for the current document. It returns `AmbiguousRoute` when
several capabilities are valid. `translate_with_capability` is the explicit
path used by the CLI `--capability` option.

## Current capability matrix

A check mark identifies a registered semantic route for the language.

| Language | Score | Pattern | Transform | Tuning | Harmony | Routing | Automation | Carrier |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| Neume | yes | yes | yes | no | yes | yes | yes | text |
| LilyPond | yes | no | no | no | no | no | no | text |
| ABC | yes | no | no | no | no | no | no | text |
| SuperCollider | yes | yes | identity only, not advertised | no | no | no | no | text |
| Csound | yes | no | no | no | no | no | no | text |
| Tidal Mini | no | yes | no | no | no | no | no | text |
| Tidal | no | yes | yes | no | no | yes | yes | text |
| MusicXML | yes | no | no | no | yes | no | no | text |
| SMF | yes | no | no | no | no | no | no | binary |
| SCL | no | no | no | yes | no | no | no | text |

Route discovery tries to construct the target with the document and
requested loss policy before offering that route for the document.

## Score route

The score focus is `Composition<AnnotatedMidiEvent>`. Its codecs are Neume,
LilyPond, ABC, SuperCollider, Csound, MusicXML, and SMF.

`ScoreComplement` retains:

- exact source carriers for visited languages;
- voice bus, MIDI channel, role, and pattern identity;
- meters that are not native in a target;
- composition and section identity and metadata.

Every completed score translation carries a `TranslationPlan`. Each field is
classified as `Native`, `Normalized`, `Retained`, or `Rejected`. The default
policy rejects target construction when required information would be lost.
`TranslationPolicy { allow_lossy: true }` permits only the losses reported by
that target profile.

ABC currently accepts the tested one-voice score form. SuperCollider and
Csound construct finite executable scores, not arbitrary synthesis graphs.
MusicXML preserves a partwise score carrier. SMF preserves a binary standard
MIDI file carrier and cannot be shown as UTF-8 source.

## Pattern route

The pattern focus is a source-ordered map of named
`Pattern<AnnotatedMidiEvent>` values with one cycle of material. Neume, full
Tidal, Tidal Mini, and finite SuperCollider patterns implement this route.

`PatternComplement` retains exact layouts, order, tempo, bus and channel
identity, Tidal source functions and channel forms, and cycle length.

The base pattern route rejects structural transforms and target controls.
For example, `fast 2 $ s "bd sd"` belongs to the transform route. A Tidal
`# gain "0.8"` control does not become an unexplained pattern annotation.

## Transform route

The transform focus is a map of stable pattern identities to typed
`TransformTerm` values. `TransformComplement` retains the base patterns and
their `PatternComplement`.

Neume and full Tidal can translate structural transforms that change a pattern.
The supported corpus covers current typed forms such as `fast`, `slow`, `rev`,
and the implemented `every` combinations. SuperCollider's finite target can
accept only identity transforms. That constructor is tested directly but does
not cause document discovery to advertise a structural transform route.

LilyPond, ABC, Csound, Tidal Mini, MusicXML, SMF, and SCL do not implement this
capability.

## Tuning route

SCL implements the tuning route over `TuningTable`. `TuningComplement` retains
exact visited layouts, Scala interval tokens and description, base key, and
reference frequency.

Use SCL for tuning tables. Neume has no target syntax for the SCL tuning route.

## Harmony route

The harmony focus is an ordered list of spelling-aware
`neume_tonal::TonalChord` values. Neume contributes a bounded structural
chord-symbol list. MusicXML contributes structural harmony elements. The route
reuses the tonal owner rather than reducing a chord to pitch-class integers or
copying it into a bridge DTO.

The score route normalizes enharmonic spelling when its event representation
does not carry a spelling. The harmony route retains chord roots, quality, extensions,
alterations, omissions, suspension, inversion or slash-bass information, and
the exact target-specific carrier represented by its complement.

Neume and MusicXML are the only current harmony codecs. Other grammar
languages do not gain harmony support merely because they can spell notes.
Both codecs satisfy checked same-language lens laws. A structural MusicXML
source can construct Neume harmony. Raw Neume-to-MusicXML construction is
unsupported because a chord list has no MusicXML voice, entity, or onset
slots. After MusicXML has supplied that complement, the library can propagate
same-arity Neume edits back into those existing slots.

## Routing route

The routing focus uses the existing `neume_bus::TypedBus` and `PortKind`
owners. Voice attachments retain distinct stable connection identities.

Current native witnesses are:

- Neume target bus declarations and voice-to-bus attachments; and
- constant numeric Tidal `orbit` controls represented as
  `TypedBus::Sink { kind: PortKind::Osc, name: "superdirt:orbit:N" }`.

Dynamic orbit expressions and invented target connections are rejected. The
typed complement retains target-specific carriers. An unchanged put preserves
the exact native source. Same-language projection, edit, and put laws are
supported. Raw Neume-to-Tidal or Tidal-to-Neume routing construction is
rejected today because the route cannot infer a target carrier or a lawful
identity correspondence. A caller must supply those facts explicitly before a
pairwise route can exist.

## Automation route

The automation focus uses `neume_effect::ParamAutomation`, keyed by stable
`(owner, parameter)` identity.

Current native witnesses are numeric Neume statements of the form
`param HOST.PARAM = NUMBER` and numeric full Tidal `# CONTROL "MINI"` control
patterns. Dynamic Neume expressions are unsupported until a lawful expression
evaluator exists. Tidal Mini alone is not a full automation document target.
Same-language projection, edit, and put laws are supported. Raw cross-language
construction is rejected because native parameter addresses do not establish a
lawful owner and parameter mapping in the other language.

## Ambiguity

One source can project through more than one capability. A simple Neume voice
can be both a finite score and a cyclic pattern. The target may implement both.
In that case `translate_document(source, target, policy)` returns
`ScoreRouteError::AmbiguousRoute` with the valid capability names. Use
`translate_with_capability` or CLI `--capability` to state the intended
meaning. Registry priority never resolves semantic ambiguity.

## Fully supported examples

These are representative of checked route corpora:

| Source | Target | Capability | Result |
|---|---|---|---|
| one-voice finite Neume notes | LilyPond | score | native notes, rests, duration, tempo, and voice identity with explicit field report |
| Neume drum patterns | Tidal | pattern | named full Tidal connections with the same projected pattern focus |
| Neume `fast(2) |> rev` chain | Tidal | transform | equivalent typed transform terms and retained base patterns |
| MusicXML partwise score | SMF | score | binary SMF output beginning with `MThd`, subject to explicit loss policy |
| SCL interval list | SCL | tuning | same tuning focus with reference state retained in the complement |
| MusicXML structural harmony | Neume chord-symbol list | harmony | ordered spelling-aware `TonalChord` focus with MusicXML identity and timing retained |
| Neume bus attachment | edited Neume routing document | routing | same typed bus and stable attachment identity with exact unchanged put |
| Tidal constant orbit | edited Tidal routing document | routing | same typed OSC sink and connection identity |
| numeric Neume parameter | edited Neume automation document | automation | same stable owner and parameter identity with numeric value |
| numeric Tidal control | edited Tidal automation document | automation | same native address and numeric automation focus |

"Supported" means that the current route constructs and reparses the checked
focus under its stated complement and loss policy. It does not mean that every
program in either source language is supported.

## Explicitly unsupported examples

| Request | Why it fails |
|---|---|
| arbitrary SuperCollider `SynthDef` to ABC | a synthesis graph is not a finite annotated score |
| Tidal `fast` expression through the pattern route | structural transformation belongs to the transform route |
| nonidentity transform to SuperCollider | the current finite constructor accepts identity only |
| SCL to Neume through score | SCL owns tuning data, not score events |
| Tidal or SMF through harmony | neither language has a registered spelling-aware harmony codec |
| raw Neume chord list to MusicXML harmony | the source supplies no MusicXML voice, entity, or onset slots |
| dynamic Tidal orbit expression through routing | the route requires a constant numeric orbit |
| dynamic Neume parameter expression through automation | no lawful expression evaluator is registered |
| raw Neume routing to Tidal orbit | no target carrier or lawful attachment identity mapping was supplied |
| raw Neume automation to Tidal control | native addresses alone do not define a lawful cross-language identity mapping |
| SMF in a text-only TUI pane | SMF is a binary carrier |
| arbitrary conversion between any two grammar languages | grammar availability does not establish a semantic route |

## Evidence revision 8

`EvidenceManifest` revision 8 separates six claim classes:

1. Panproto grammar shape round trip;
2. exact operational source-byte round trip;
3. capability-indexed semantic route laws;
4. retained complement and route-scoped loss accounting;
5. independent downstream parse; and
6. independent downstream execution.

Every language record covers all seven `RouteCapability` values exactly once.
A route law result names its corpus, equivalence, and case count or its explicit
unsupported reason. Adding a capability to the authoritative route enum makes
an incomplete evidence manifest invalid.

The SCL codec preserves the checked semantic schema section and normalizes
comments and layout. The checked MusicXML and SMF paths retain exact source
bytes.

Downstream results remain independent. Emitting a Csound document does not
prove that Csound parsed or rendered it. A verified downstream result requires
the exact runner identity and version, invocation profile, corpus, artifact,
and SHA-256 digest. `not_run`, `rejected`, and `verified` are distinct states.
