# Hold on to the outer voices

Keep C5 and D5 in the soprano. Give the bass C3 and B2. Listen for the
interval opening as the soprano rises and the bass falls. The two voices
move in *contrary motion*.

```sh
neume play examples/book/satb-counterpoint/02-hold-outer-voices.neu \
  --output canticle-outer.wav --seconds 4
```

An *anchor* fixes one voice's pitch at one position. Import `anchor` and
`ranges`, then set the voice ranges and the four anchors.

```neume
domains = ranges(bass=[43, 55], tenor=[48, 64], alto=[55, 72], soprano=[72, 81])
authorship = [anchor(:soprano, 0, 72), anchor(:soprano, 1, 74), anchor(:bass, 0, 48), anchor(:bass, 1, 47)]
```

We're still listening to the soprano and bass as written. When we
ask for all the voices on the next page, we'll give the package these
bindings and choose `:chorale` as our rule family. If you did want to
write an E for the alto yourself, one way would be to add an anchor
at position zero with pitch `64`, which lies in that voice's range.
[Open Music Theory on voice leading](https://musictheory.pugetsound.edu/mt21c/VoiceLeading.html)

[Previous, write two frames](01-melody-and-harmonic-frames.md) ·
[Next, fill in the inner voices](03-global-realization.md)
