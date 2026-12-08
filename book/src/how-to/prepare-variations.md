# Vary a phrase before playback

Keep three versions of the lead in one score. Choose which pattern
to prepare with the `variation` setting.

```neume
{{#include ../../../examples/small/voices/guarded_scan.neu}}
```

At 3 or higher, `scan` produces four entries of the two-note motif.
The first is the motif as written. Each successive entrance rises a
whole tone from the previous one. At 1 or 2, the voice prepares one
statement of the motif. Below 1 it prepares a silent bar.

Make a rehearsal copy and hear its rising version.

```console
cp examples/small/voices/guarded_scan.neu lead.neu
neume play lead.neu --no-loop --output rising.wav --seconds 10
```

Change `variation` to `1` and render a second take. Its first two
attacks should match `rising.wav`. The shorter take has one statement
where the first take climbs through four.

```console
neume play lead.neu --no-loop --output single.wav --seconds 10
```

To try a preparation error, set `variation` back to `3` and make the
first guard `level if level`. The guard needs a boolean comparison.

In a live set, prepare the versions as clip scenes when the performer
needs to choose on the beat. [Choose a reply with CV or MIDI](route-cv-in.md)
[Pattern match](../reference/expressions.md#pattern-match) ·
[Transform scan](../reference/composition-operators.md#accumulate-a-transform-with-scan) ·
[Launch clips in the TUI](../tutorials/05-tui-tour.md)
