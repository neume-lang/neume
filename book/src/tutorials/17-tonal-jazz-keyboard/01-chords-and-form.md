# Write three chord changes

Play D, G, and C, one root per bar. Write the opening changes of
*Afterglow* as chord symbols so the bass and keyboard can use the same
progression.

```neume
use org.neume.tonal.western exposing [chord_symbol]

changes = [chord_symbol('Dm9'), chord_symbol('G13'), chord_symbol('Cmaj9')]
```

```sh
neume play examples/book/tonal-jazz-keyboard/01-three-changes.neu \
  --output cadence-roots.wav --seconds 7
```

`roots` orders the three one-note bass patterns. `changes` holds the
progression as a list of chord symbols. Put G before D and you hear a
different progression with the same three chords. Keep the original
order for the keyboard voicings.

[Next, choose voicings across the cadence](02-global-voicing.md)
