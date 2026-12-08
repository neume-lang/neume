# File formats

Export MIDI for a sequencer, MusicXML or Lilypond for notation, or RPP
for a Reaper project. Pass the format to `neume export -f FORMAT`.
Use `neume play --output PATH` to render audio.

On success, the command also prints one compact JSON export report to stdout.
Its common envelope records the selected target, support status, requested and
exported voice identities, any hard voice limit, and stable references to
diagnostics owned by the relevant writer or adapter. Voice and diagnostic
ordering is deterministic. A supported report cannot omit a requested voice.
The multi-voice CLI Lilypond limitation is reported as unsupported with no
exported voices before the command exits, so it never describes a partial file
as a success.

The export report describes one CLI writer invocation. For parse and emit
operations through structural foreign-language lenses, use
`StructuralLossEvidence` and `MusicXmlRoundTripAudit`.

## Standard MIDI File

```text
neume export -i FILE -o out.mid -f midi
neume export -i FILE -o one-voice.mid -f midi --track-name VOICE
```

Module: [`crates/neume-output/src/midi.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-output/src/midi.rs).

For a multi-voice `.neu` source without `--track-name`, the CLI calls
`write_multi_voice_midi` and writes a Type 1 Standard MIDI File. It contains a
conductor track followed by one named MIDI track per voice. A single-voice
source, or an explicit `--track-name`, uses the Type 0 single-track writer.
Scheduled MIDI channels are retained in the note and controller messages.

The MIDI clock division uses the program's `@ppq` directive, defaulting to
480. The conductor or single track carries the initial tempo and a
`TimeSignature` derived from `@meter`. A program tempo timeline emits later
tempo metas too; ramps are sampled into a beat-spaced staircase. `@composer`
and `@album` share a `Copyright` meta when either is present. A grouped cycle
adds marker metas at its group onsets. Source sections are not emitted as MIDI
section markers.

Note-on and note-off pairs are emitted for every event. Velocity 0 is treated as note-off per convention.

## MPE MIDI

```text
neume export -i FILE -o out-mpe.mid -f mpe
```

Module: [`crates/neume-output/src/mpe.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-output/src/mpe.rs).

The current multi-voice CLI path combines every scheduled voice into one
tuning-relative degree pattern, combines their control streams, and writes a
Type 0 MPE file through `write_mpe_with_metadata`. Each overlapping note gets
an exclusive lower-zone member channel and channel-local pitch bend. The one
MPE track does not retain source voices as separate tracks. `--track-name`
restricts the input to one voice before MPE realization.

## MusicXML 4.0

```text
neume export -i FILE -o out.xml -f musicxml
```

Module: [`crates/neume-output/src/musicxml.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-output/src/musicxml.rs).

Writes a `<score-partwise>` MusicXML 4.0 document. Without `--track-name`, a
multi-voice source becomes one `<part>` per voice. Measure boundaries and the
first measure's time signature follow `@meter`; the clef is always treble.
Pitch and duration are written as `<note>` elements with `<pitch>`,
`<duration>`, and `<voice>` children, and simultaneous notes become a chord
group. Dynamics, velocity, articulations, slurs, tempo, key changes, and time
signature changes are not emitted.

The writer has two entry points:

- `write_musicxml_with_composer(pattern, path, opts, composer)`: a single-part document for one voice's pattern, adding an `<identification><creator type="composer">` block when `composer` is non-empty. `write_musicxml` is the same call with an empty composer.
- `write_multi_voice_musicxml(voices, path, opts)`: a multi-part document, one `<part>` per voice.

The CLI uses `write_multi_voice_musicxml` for an unfiltered multi-voice source
and `write_musicxml_with_composer` for one selected voice.

`MusicXmlOptions` carries the part name, part id, divisions, PPQ, bar length,
meter, and `work_title`. The composer name is a separate argument to the
single-part `write_musicxml_with_composer` API. The export command obtains
title and composer metadata from source directives; it has no `--title` or
`--composer` flag and the multi-part writer does not emit composer credit.

## Lilypond

```text
neume export -i FILE -o out.ly -f lilypond --track-name VOICE
```

This writer produces a sequential expression block. It rounds note
and rest lengths to supported reciprocal durations. Use the
[semantic score route](foreign-languages.md#score-route) when you need a
complete score with separate voices and its supported simultaneous
notation.

Module: [`crates/neume-foreign/src/views/lilypond_view.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-foreign/src/views/lilypond_view.rs) plus emission helpers in [`crates/neume-foreign/src/bridges/lilypond_emit.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-foreign/src/bridges/lilypond_emit.rs).

The CLI export path selects one scheduled pattern and passes it to
`pattern_to_lilypond`. The grammar-driven result is one Lilypond expression
block containing pitches, rests, and durations. It does not carry the source
tempo, metadata, bus label, or multiple voice blocks. A multi-voice source
without `--track-name` is rejected as ambiguous.

The rejection report carries a `maximum_voices` value of 1 and the stable
diagnostic code `lilypond.cli.single_voice_limit`. The limit applies to
the CLI pattern writer. The semantic score route
used by `neume convert` and the TUI emits a `\version "2.24.0"`
preamble, optional tempo, and one encoded `\new Voice` block per
translatable voice.

## Reaper RPP

```text
neume export -i FILE -o out.rpp -f rpp
```

Module: [`crates/neume-output/src/rpp.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-output/src/rpp.rs).

Writes a Reaper `.rpp` project file. Without `--track-name`, it contains one
named track and one in-project MIDI item per voice. MIDI event channels remain
inside each item. The project header carries one constant tempo and project
title. Device chains, automation, sends, explicit track routing, and tempo
automation are not emitted.

Open the RPP in Reaper to continue editing the arrangement.

## 16-bit stereo WAV (offline render)

```text
neume play FILE --output out.wav --seconds 252
```

Not via `neume export`; the `play` subcommand handles the offline render path. The runtime runs in tight-loop mode at 48 kHz with a 512-frame block size and writes a 16-bit stereo WAV using [`hound`](https://crates.io/crates/hound).

Useful for streaming-delivery masters (the WAV is what you'd feed to `neume meter --master` for LUFS check, then to a streaming-platform ingestion).

## Control patterns (JSON)

```text
neume export -i pattern.json -o out.mid -f midi
```

The `export` subcommand also accepts JSON-shaped `Pattern<MidiEvent>` on stdin or as a file. This is useful when you build a pattern programmatically (in Rust, Python via FFI, etc.) and want to render it without going through the `.neu` source.

Module: [`crates/neume-output/src/control.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-output/src/control.rs) for the related control-pattern serialisation used by foreign-view bridges.

## Format compatibility matrix

| Feature | MIDI | MPE | MusicXML | CLI Lilypond | Reaper RPP |
| --- | --- | --- | --- | --- | --- |
| Multi-voice source without a filter | Type 1, one track per voice | One combined Type 0 track | One part per voice | Rejected, select a voice | One track per voice |
| Pitched notes | Yes | Yes, tuning-relative | Yes | Yes | Yes |
| Velocity | Yes | Yes | Not emitted | Not emitted | Yes |
| Initial tempo | Tempo meta | Tempo meta | Not emitted | Not emitted | Project header |
| Tempo automation | Tempo-meta staircase | Tempo-meta staircase | Not emitted | Not emitted | Not emitted |
| Meter | Time-signature meta | Time-signature meta | Initial time signature | Not emitted | Fixed 4/4 header |
| MIDI channel | Retained | Reassigned to MPE members | Not emitted | Not emitted | Retained in MIDI events |
| Source title | Track/conductor name | Track name | Work title | Not emitted | Project title |
| Sends and effects | Not emitted | Not emitted | Not emitted | Not emitted | Not emitted |

MIDI and Reaper preserve note data and voice separation. MPE preserves
continuous tuning but intentionally uses member channels rather than
source-voice tracks. MusicXML preserves score parts. CLI Lilypond export is a
single selected notation block.

## Capability evidence inventory

Each row links a format's behavior to its command, API, or executable test.

| Claim | Command or public API | Executable evidence |
| --- | --- | --- |
| Multi-voice MIDI is Type 1 with one track per voice | `neume export -f midi`; `write_multi_voice_midi` | `export_neu_multi_voice_midi_writes_type1_track_per_voice` |
| MPE combines scheduled notes in one Type 0 MPE track without dropping event content | `neume export -f mpe`; `write_mpe_with_metadata` | `multi_voice_artifacts_retain_every_requested_note`; `export_named_tuning_as_mpe_emits_nonzero_per_note_bend` separately verifies bend realization |
| Multi-voice MusicXML has one part per voice | `neume export -f musicxml`; `write_multi_voice_musicxml` | `export_neu_multi_voice_musicxml_writes_part_per_voice` |
| Reaper export has one track per voice | `neume export -f rpp`; `write_rpp` | `export_neu_multi_voice_rpp_writes_track_per_voice` |
| CLI Lilypond needs a selected voice for multi-voice input | `neume export -f lilypond --track-name VOICE`; `pattern_to_lilypond` | `export_neu_multi_voice_lilypond_requires_track_name` |
| The semantic LilyPond score route preserves multiple voice blocks | `neume convert --from lilypond --to musicxml --capability score`; `LilypondScoreCodec` | `lilypond_parallel_music_preserves_real_polyphony` |
| A supported export report accounts for every requested voice | `ExportReport::supported`; every `neume export` target mapping | `common_envelope_laws_hold_for_every_target`; `successful_cli_reports_account_for_every_voice` |
| Export report JSON is deterministic for all five target mappings | stdout from `neume export` | `report_json_is_deterministic_for_all_five_target_mappings` |

## See also

- [Reference: CLI](./cli.md)
- [Reference: foreign-language bridges](./foreign-languages.md)
- [How-to: render to MIDI / MusicXML / Reaper RPP / Lilypond](../how-to/render-to-files.md)
- Implementation: [`crates/neume-output/`](https://github.com/neume-lang/neume/tree/main/crates/neume-output).
