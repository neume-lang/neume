# Translate one phrase to another language

A SuperCollider score can play a four-note phrase once. A Tidal pattern
can loop the same notes. Save the phrase as `motif.neu` and export it
both ways.

```neume
@bpm 120
voice lead on synth = "c4 e4 g4 b4"
```

## Choose the boundary for the phrase

Ask for SuperCollider without specifying what the result should
represent.

```sh
neume convert --from neume --to supercollider motif.neu
```

Neume reports that more than one route applies. A *semantic capability*
specifies what to carry over. Select `score` for a finite sequence of
onsets.

```sh
neume convert --from neume --to supercollider \
  --capability score motif.neu --output motif.scd
```

For Tidal, let's give those four notes to a stream as a repeating
`pattern`. Use the same file.

```sh
neume convert --from neume --to tidal \
  --capability pattern motif.neu --output motif.hs
```

Compare the two files. The `.scd` file schedules individual events, and
the `.hs` file names a pattern and connects it to a stream.

## Take one operation with you

Append `|> rev` to the voice so the phrase starts on B. Choose
`transform` to export `rev` itself. The person receiving the file can
then apply the operation to other notes.

```sh
neume convert --from neume --to tidal \
  --capability transform motif.neu --output operation.hs
```

Find `rev` in `operation.hs` and try replacing its input. It reverses
the new notes too. Export the reversed phrase with `score` and you get
the notes and times produced by the transform.

You can also specify capabilities for a tuning table or an
authored harmony. If you want to play the result in another
application, try the host guides.
[Foreign-language routes](../reference/foreign-languages.md) ·
[Use SuperCollider](../how-to/use-supercollider.md) ·
[Connect a host or device](../reference/integration-contracts.md)

[Hear and compose around an oriented rhythmic cycle](09-son-clave/index.md).
