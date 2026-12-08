# Crate boundaries

Changes to melodic-frame names belong to source and package code.
Changes to the delivery of a realized pitch belong to materialization
and runtime code. Use the table to identify the crate that owns the
value you are changing.
[Workspace crate map](../../book/src/reference/crate-map.md)

| Value or boundary | Owner |
| --- | --- |
| Time, events, patterns, semantic IDs, and core schemas | `neume-core` |
| Theories, equations, law checking, and concrete algebra models | `neume-cat` |
| Contexts, diagrams, regions, analyses, and structural provenance | `neume-structure` |
| Typed structural transforms, optic registration, and evaluation traces | `neume-transform` |
| Algorithms that infer or describe musical properties | `neume-analysis` |
| Generic musical realization requests, constraints, correspondence, search, and materialization | `neume-realize` |
| Package definitions, component contracts, certified model registration, and registry snapshots | `neume-package` |
| Tonal, serial, spectral, modal, and cyclic vocabulary and implementations | Domain crates such as `neume-tonal` and `neume-cyclic` |
| One-way event-pattern operations | `neume-pattern-transform` |
| Syntax and source-level semantic compilation | `neume-grammar` and `neume-dsl` |
| Reusable composition root and the bundled selection | `neume-app` and `neume-standard`, respectively |
| Structural codecs for the general musical carriers | `neume-panproto` |
| Revisioned application command, query, and subscription interface | `neume-control` |
| Project specification and lock, live session state, and checked bundle transport | `neume-project`, `neume-live`, and `neume-bundle`, respectively |
| Portable event processing and native audio, MIDI, OSC, and plug-in I/O | `neume-engine` and `neume-rt`, respectively |

## Structure, packages, and the application

Shared carriers hold information that several musical models use.
A richer chord spelling, for instance, belongs to the tonal package.
A correspondence between abstract members and concrete voices belongs
to the shared structure and realization boundary. Package code depends
on those carriers and supplies the registered behavior.

The application passes package definitions and realization boundaries to
the composition root. The compiler resolves operations against the resulting
snapshot. The tested external package uses the same scheduler as the
bundled packages.
[External package tests](../../crates/neume-cli/tests/cross_theory_acceptance.rs) ·
[Package contract](../../crates/neume-package/README.md)

## Structural projections and output

Use the codec owned by the value you need to interchange.
`neume-panproto` covers the general structure, transform, and
realization value families. `neume-dsl` owns source denotation and
the elaborated-program codec. `neume-realize` owns the event-bearing
materialization codec. History and olog queries have their own
Panproto projections.

A foreign source view belongs with its grammar, complement, and route
evidence in `neume-foreign`. An editable domain view can use its
package-owned optic. Concrete export writers live in `neume-output`
and consume scheduled values. These ownership choices let a single
materialization supply several outputs. [Foreign-language views](../../book/src/explanation/semantics/06-transforms-and-optics.md) ·
[Export reference](../../book/src/reference/file-formats.md)

## Runtime edges

The live application assembles source, session, device, and output
owners on the control side. The portable engine executes bounded
work over prepared events and buffers. The native host supplies device
I/O, plug-in hosting, and the audio callback. Put format parsing,
package resolution, device discovery, and instance activation on the
control side of that callback.

Integrations enter through the owning boundary. For instance, a host can
send revisioned transport commands through `neume-control`, or pass
prepared frame batches to the C renderer in `neume-sdk`.
[Application control](../../book/src/reference/application-control.md) ·
[Render batches](browser-render-abi.md) ·
[Real-time checks](generalized-musical-behavior-baselines.md)
