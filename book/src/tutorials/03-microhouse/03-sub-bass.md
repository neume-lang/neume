# 3. Build a bass phrase

Turn four copies of a one-bar bass figure into a phrase by changing its
last D to F. Listen for that F at the end of the fourth bar.

## Start with one bar

Add a destination for the bass and a name for its pattern above the
voices. Then append the new voice.

```neume
instrument sub = synth :deep_bass
let sub_a = "~ d2 ~ d2 ~ d2 ~ d2"
voice sub on sub = sub_a |> repeat(4)
```

Each bass note shares an eighth-note slot with a hat. Listen for the
low note just after each kick. If you can hear the hat but have
trouble making out the bass, try headphones that can play D2.

```console
neume play microhouse.neu --output bass-repeat.wav --seconds 8
```

## Change the end of the phrase

Add `sub_b` after `sub_a` and give it F for its last note. Replace the
bass voice so it plays three copies of `sub_a` followed by `sub_b`.

```neume
let sub_b = "~ d2 ~ d2 ~ d2 ~ f2"
voice sub on sub = sub_a >> sub_a >> sub_a >> sub_b
```

The `>>` operator places its right pattern after its left pattern.
We call this *sequential composition*. It takes the same four bars
as `repeat(4)` did. Listen for F in the final eighth-note slot. I hear
the three unchanged bars differently once there's a fourth bar to
close the group, a small example of how we hear structure above the
beat [@lerdahl1983generative].

```console
neume play microhouse.neu --output bass-phrase.wav --seconds 8
```

Try putting `sub_b` at the beginning. The F moves three bars earlier
and stays on the last eighth of its bar. Put `sub_b` back at the end
before we add the chords.

[Bass checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-03-bass.neu) ·
[Next, add a chord to each bar](04-harmony.md) ·
[Composition operators](../../reference/composition-operators.md)
