# Export a score or render audio

Export MIDI or notation to edit the notes elsewhere. Render WAV to capture
the Neume mix. The examples use the same pad part from the microhouse
score.

```console
cp examples/compositions/microhouse_d_dorian.neu microhouse.neu
```

Substitute your own source path if you're working on another score.

## MIDI

```text
neume export -i microhouse.neu -o /tmp/microhouse.mid -f midi
neume export -i microhouse.neu -o /tmp/kick.mid       -f midi --track-name kick
```

Open `microhouse.mid` in a MIDI editor. The Type 1 file has a conductor
track and a track for each voice. The second command extracts the kick
into a single Type 0 track. If you've written a tempo curve, the MIDI
file approximates it with discrete tempo changes. The meter and any
cycle markers are carried by the export.

## MPE

```text
neume export -i microhouse.neu -o /tmp/pad-mpe.mid -f mpe --track-name pad
```

Overlapping notes receive exclusive member channels and channel-local
pitch bends under the active tuning. Without a voice selector, Neume
combines all scheduled notes and controls into one Type 0 MPE track.
Overlapping notes in the complete microhouse arrangement exceed the available
member channels. Select the pad line for this export.

## MusicXML

```text
neume export -i microhouse.neu -o /tmp/microhouse.xml -f musicxml
```

Writes a partwise MusicXML 4.0 document with one `<part>` per voice. Measure
boundaries and the initial time signature follow `@meter`. Notes, rests,
durations, and simultaneous chord groups are retained. Velocity, dynamics,
articulations, slurs, tempo, and later meter changes are not emitted. Set
work-title metadata in the source before exporting.

## Lilypond

```text
neume export -i microhouse.neu -o /tmp/microhouse-pad.ly -f lilypond --track-name pad
lilypond -o /tmp/microhouse-pad /tmp/microhouse-pad.ly
```

The export writes an expression block for one selected pattern.
Notes and rests use supported reciprocal durations and overlapping
events are written in event order. A multi-voice source requires
`--track-name` for this path. The command above was exercised with
LilyPond 2.24.4 on macOS.

When you want a complete score with separate voices or simultaneous
notation, use the semantic score conversion. Save this small finite
example as `route_score.neu`.

```neume
@bpm 120
voice lead on synth = "c4 e4 g4 b4"
```

```console
neume convert --from neume --to lilypond --capability score route_score.neu --output route_score.ly
lilypond route_score.ly
```

The score adapter checks the selected loss policy during translation.
[Score route and supported forms](../reference/foreign-languages.md#score-route)

## Reaper RPP

```text
neume export -i microhouse.neu -o /tmp/microhouse.rpp -f rpp
```

Open the result in REAPER. Each voice has a track with a MIDI item. To
start from the sounds you mixed in Neume, render the stems below.

## Render to WAV

Give `neume play` an output path and the amount of the track you want to hear.

```text
neume play microhouse.neu --output /tmp/microhouse.wav --seconds 252
```

This writes a 16-bit stereo WAV at 48 kHz through the runtime's synths,
plugins, sends, mixer, and master limiter. Inspect the output with
`neume meter --master /tmp/microhouse.wav`. If you also need the aligned
contributions to the mix, use offline stem rendering.
[Offline stems](../reference/offline-stems.md)

## Render a score with Csound

Convert `route_score.neu` from the Lilypond example through the semantic
*score* route. Check the converted score with Csound before rendering.

```console
neume convert --from neume --to csound --capability score route_score.neu --output route_score.csd
csound --syntax-check-only route_score.csd
csound -d -m0 -W -o route_score.wav route_score.csd
```

The syntax check confirms Csound can read the converted score. Then open
`route_score.wav` and listen for the four notes. For the effects and mixer
state in your Neume project, use the native WAV render. [Foreign-language score route](../reference/foreign-languages.md#score-route)

## Transfer audio and notes together

A DAW handoff can keep the authored source beside its note exports and
aligned audio. Use the MIDI or REAPER file to edit the notes. Import the
stereo contributions through their DAWproject timeline if you want to
rearrange rendered audio in a DAW that accepts that format.
[DAW handoffs](../reference/integration-contracts.md#daw-handoffs)

## Programmatic API

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:render_to_midi}}
```

## See also

- [Reference: file formats](../reference/file-formats.md)
- [Reference: CLI (`export`)](../reference/cli.md)
- [Reference: foreign-language bridges](../reference/foreign-languages.md) for the Lilypond view's lens model.
