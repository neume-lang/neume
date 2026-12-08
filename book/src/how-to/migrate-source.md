# Migrate score source

Find the grammar revision for the release that last opened your score.
Start with a preview.

```console
neume migrate --check
neume migrate --from v0.1.0 --to v0.2.0 --dry-run scores/
```

A grammar revision takes the name of the first release that published
that parser. While developing a release, `HEAD` names the target parser
in the checkout. The command uses the installed grammar when you omit
`--to`.

To keep originals and compare copies, use `--output`. It keeps each
file's path relative to its input directory. Use distinct paths if you
pass several roots.

```console
neume migrate --from v0.1.0 --output upgraded/ scores/
neume parse upgraded/piece.neu
neume play upgraded/piece.neu --output upgraded.wav --seconds 10
```

To update files in place, omit `--output` and `--dry-run`. The hop from
`v0.1.0` to `v0.2.0` adds grammar rules and preserves the source bytes
of existing scores. Neume validates all inputs before writing. Each updated
file is replaced separately.

You can pass Markdown files or a documentation directory alongside
scores. The command inspects top-level `neu` and `neume` fences with
up to three leading spaces. A `review` message gives the line of a
fragment that needs manual inspection. If a block uses an mdBook
include, pass the referenced `.neu` file to the migrator. A rewrite
currently requires a closed, unindented fence.

The parser checks the syntax of each hop. After migration, use
`neume parse` to check that the score prepares, then render or play a
phrase you know well. Source migration covers forward grammar changes.
Project snapshots and package dependencies have their own upgrade
procedures. [Upgrade a prerelease installation](upgrade-prerelease.md)

## Try the installed migration

Run these commands from the repository root. `voice_simple.neu` was
valid in 0.1.0. The preview reports it as checked. The copy keeps
its original bytes as it moves through the additive grammar hop.

```console
neume migrate --from v0.1.0 --dry-run examples/small/voices/voice_simple.neu
neume migrate --from v0.1.0 --output migrated-score examples/small/voices/voice_simple.neu
cmp examples/small/voices/voice_simple.neu migrated-score/voice_simple.neu
neume parse migrated-score/voice_simple.neu
```

For comparison, run the preview on the guarded scan from the current
grammar. The preview reports a 0.1.0 syntax error at the guard.
[Vary a phrase before playback](prepare-variations.md)

```console
neume migrate --from v0.1.0 --dry-run examples/small/voices/guarded_scan.neu
```
