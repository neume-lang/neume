# 1. Route the kick

Give the kick its own synth and keep the hats and snare on the kit. A
*bus* names the route from a voice to its destination. To hear what the
destination changes, send the same kick pattern to both.

## Establish the pulse

Let's use the kit from [the first track](../02-first-track.md) as a
point of comparison. Set the tempo to 122 BPM and save the following
as `microhouse.neu`. `bd*4` divides the bar into four attacks, so we'll
have a kick on every beat.

```neume
@bpm 122

percussion drums = kit :default
let kick_bar = "bd*4"
voice kick on drums = kick_bar |> repeat(4)
```

```console
neume play microhouse.neu --output kit-kick.wav --seconds 8
```

## Give the kick its own destination

Replace the kit declaration and the kick voice with these two lines.
Keep `kick_bar` where it is (between the bus and the voice).

```neume
bus kick_bus @ ch=11 : synth 'kick909_bus'
voice kick on kick_bus = kick_bar |> repeat(4)
```

`kick_bus` uses channel 11 and the `kick909_bus` preset. The voice sends
it the same `kick_bar` as before.

```console
neume play microhouse.neu --output bus-kick.wav --seconds 8
```

Count four beats over both files and listen for how long the low sound
lasts after each hit. The rhythm is the same in each render.

[Kick checkpoint on GitHub](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/microhouse-01-kick.neu) ·
[Next, delay the offbeat hats](02-drums.md) ·
[Bus targets](../../reference/bus-targets.md)
