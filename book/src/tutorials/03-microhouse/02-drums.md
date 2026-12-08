# 2. Delay the offbeat hats

Move the offbeat hats later and leave the kick on the beat. The pause
after each kick gets longer, and the pause before the next kick gets
shorter. Use `swing`, a *pattern transform* that takes a pattern and
returns another pattern. [The kick
alone](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-01-kick.neu)

## Put the hats between the kicks

Put the kit declaration next to `kick_bus`. Give the unmodified hat
pattern a name above the voices and use it in a new voice.

```neume
percussion drums = kit :default
let hats_bar = "~ hh ~ hh ~ hh ~ hh"
voice hats on drums = hats_bar |> repeat(4)
```

With eight slots in a bar, the hat plays in the second half of each
beat. Save a copy of how that sounds so you can compare it with the
delayed version.

```console
neume play microhouse.neu --output straight-hats.wav --seconds 8
```

## Move only the hats

Put the transform above the voices and replace the hats voice so it
passes the bar through `late_hats` before repeating it.

```neume
transform late_hats = __in__ |> swing(7, 240)
voice hats on drums = hats_bar |> late_hats |> repeat(4)
```

`__in__` stands for the input to `late_hats`. At 480 ticks per quarter
note, each eighth takes 240 ticks. Count them from zero. `swing(7, 240)`
delays the hats at positions 1, 3, 5, and 7 by seven ticks.

```console
neume play microhouse.neu --output late-hats.wav --seconds 8
```

Seven ticks may be difficult to hear on a first pass. Try 40. If
you count the kick as “one” and the hat as “and,” you'll hear the
“and” move toward the next beat. Restore 7 and add the backbeat from
our first track. Put its binding above the voices.

```neume
let snare_bar = "~ sd ~ sd"
voice snare on drums = snare_bar |> repeat(4)
```

[Drums checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-02-drums.neu) ·
[Next, write a four-bar bass phrase](03-sub-bass.md) ·
[Pattern transforms](../../reference/transforms.md)
