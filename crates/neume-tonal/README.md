# neume-tonal

Use `ChordSymbol` to retain a lead-sheet chord's spelling and inversion
until voicing. Use `TonalChordBuilder` to construct a chord directly. The package represents qualities,
extensions, omissions, and polychords. Its contextual analyses
can relate a sonority to a progression or a Roman numeral.

The keyboard tutorial starts with a short progression and then
lets the realization choose voicings within a given range. Try
moving one anchor and see how it changes the other voices.
The voicing model can account for motion, spacing, and register.
Structural-to-MIDI and notation views retain where the realized
notes came from.

Neume's standard assembly includes this package. Its Western
tonal vocabulary makes 12-EDO, tertian, and lead-sheet conventions
explicit so another package can make different choices.
[Keyboard voicing tutorial](../../book/src/tutorials/17-tonal-jazz-keyboard/index.md) ·
[Tonal types and policies](src/lib.rs) ·
[Representing traditions](../../book/src/explanation/representing-traditions.md)

[MIT license](../../LICENSE)
