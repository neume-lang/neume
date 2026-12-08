# Fill in the inner voices

Choose inner voices that fit the current chord and lead into the next.
The search compares paths through the chords, discards transitions that
break the rules, and charges for pitch movement on the remaining
transitions.

Add `satb_plan` and `satb` to the import. Use our `frames`, `domains`,
and `authorship` bindings as before and replace the two literal
voices with this plan and its realized voice. `maximum_candidates`
bounds the work at each position.

```neume
canticle = satb_plan(frames, ranges=domains, anchors=authorship, rules=:chorale, motion_weight=2, maximum_candidates=4096)
realized = realize(canticle, with=satb(), seed=3390512158)
voice ensemble on choir = realized
```

```sh
neume play examples/book/satb-counterpoint/03-realize-two-frames.neu \
  --output canticle-four-parts.wav --seconds 4
neume inspect source-provenance examples/book/satb-counterpoint/03-realize-two-frames.neu \
  --binding realized --position 1 --detail expanded
```

In the report, find the four `assignment` lines. The soprano's `74`
and the bass's `47` are the notes we gave it. The search put G in the
alto and in the tenor at different octaves (`67` and `55`). Try
following the upper G through the change to the second chord. You
can inspect position zero to see what was there in the first chord.

In a copy, set the soprano anchor at position 1 to `73` and run the
inspection again. C sharp has pitch class `1`, which the frame omits.
The error identifies the voice, pitch, and position of the conflict.

[Previous, hold on to the outer voices](02-anchors-and-rules.md) ·
[Next, shape the longer study for listening](04-render-and-listen.md)
