# 5. Take the drums out

Play the groove twice, with a four-bar break for bass and pad in
between. Give each drum voice four bars of silence so all three come
back together.

## Put four bars of silence in the kick voice

Add a binding for the existing kick phrase. Then replace the kick voice.

```neume
let kick_phrase = kick_bar |> repeat(4)
voice kick on kick_bus = kick_phrase >> rest(4) >> kick_phrase
```

Our kick phrase already takes up four bars. Add `rest(4)` and the
sum is eight, so the second kick phrase starts at bar 8 (we count
from 0). A `~` would give one slot inside a quoted bar. Here we need
silence measured in bars so we can put it between two phrases.

Apply the same changes to the hats and snare.

```neume
let hats_phrase = hats_bar |> late_hats |> repeat(4)
let snare_phrase = snare_bar |> repeat(4)
voice hats on drums = hats_phrase >> rest(4) >> hats_phrase
voice snare on drums = snare_phrase >> rest(4) >> snare_phrase
```

Repeat the bass and pad patterns across all twelve bars. They will play
on their own during the break.

```neume
voice sub on sub = (sub_a >> sub_a >> sub_a >> sub_b) |> repeat(3)
voice pad on keys = pad_plan |> repeat(3)
```

## Name the three parts

Add one `section` per four-bar span. We'll use these labels to find the
break when we play the arrangement in the TUI.

```neume
section 'groove' bars 0..4 voices all
section 'break' bars 4..8 voices all
section 'return' bars 8..12 voices all
```

A *section* gives us a name for a range of bars and the voices we
want to consider there. `4..8` gives us bars 4, 5, 6, and 7, and
`voices all` includes the bass and pad along with the three drum
voices. Thus we can select the break as a section and still trace
what we hear back to the individual voice expressions.

```console
neume play microhouse.neu --output arrangement.wav --seconds 25
```

Change the kick to `rest(5)` and listen at bar 8. The hats and snare
still enter at the start of `return`. The kick comes in at bar 9,
because its voice determines its timing. Restore `rest(4)` to bring all
three in together.

[Arrangement checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-05-arrangement.neu) ·
[Next, mix the kit and add an echo](06-mixing.md) ·
[Arrangement and session playback](../../explanation/arrangement-vs-session.md)
