# neume-structure

A `MusicalDiagram` can represent five parts and their entries in a cycle
before a realizer chooses the notes. It records entities and ordered
relations. `MusicalContext` holds the meter, tuning, and instrumental
capabilities. Stable typed IDs connect analyses and derived results
to their sources.

Use package-defined sorts for the domain values. A chord voicing,
a serial row, and a cyclic role can have different sorts while
using the same diagram and provenance machinery. The crate also
provides region, analysis, correspondence, and derivation carriers.
Its accepted values can cross a checked Panproto boundary through
the separate workspace crate `neume-panproto`.
[Generalized musical structure](../../book/src/explanation/generalized-musical-structure.md) ·
[Structural-system reference](../../book/src/reference/structural-system.md) ·
[Diagram API and examples](src/diagram.rs)

[MIT license](../../LICENSE)
