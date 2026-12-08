# Your first track

Play the kick from [Your first sound](01-first-sound.md) under a snare
on beats 2 and 4, then repeat the bar four times. Copy `hello.neu` to
`first-track.neu` before adding the new voice.

## Repeat a bar

Give the kick bar a name with `let` and pass it to `repeat`. Replace the
previous voice declaration with these two lines.

```neume
let kick_bar = "bd ~ bd ~"
voice kick on drums = kick_bar |> repeat(4)
```

The `|>` operator passes the pattern on its left to the operation on
its right. Thus `repeat(4)` gets our one bar and returns four bars.
Run this once and see if you can hear where one bar ends and the next
one begins.

```console
neume play first-track.neu --output kick.wav --seconds 8
```

## Put a snare between the kicks

Our kick leaves beats 2 and 4 open. I'll put the snare on those beats
by putting `sd` where the kick had a rest. Add a separate voice with
the same destination, `drums`.

```neume
voice snare on drums = "~ sd ~ sd" |> repeat(4)
```

Move a rest in the snare pattern and listen again. The snare shifts
while the kick stays on beats 1 and 3. Restore the snare before adding
the hats.

Add a closed hi-hat on every eighth note.

```neume
voice hats on drums = "hh*8" |> repeat(4)
```

There is one slot in the quoted pattern, so the slot takes the whole
bar. `hh*8` divides it into eight equal attacks. `repeat(4)` then
copies that bar four times. You can hear the difference by changing
only the 8 to a 4, which gives you a hat on every beat.

## Play a pitched part

For the bass, I want A on the first two offbeats and a different pitch
on each of the last two. We can write pitches directly into a pattern.
For instance, `a2` is A in octave 2. Put the instrument declaration
above the voices and add the new voice at the end.

```neume
instrument bass_synth = synth :bass
voice bass on bass_synth = "~ a2 ~ a2 ~ c3 ~ e3" |> repeat(4)
```

The bass bar has eight slots. Count four beats as you did for the kick.
Each bass note sounds with a hi-hat on the offbeat.

```console
neume parse first-track.neu
neume play first-track.neu --output first-track.wav --seconds 8
```

We'll use the same arrangement of independent voices in the next
piece. In particular, we'll be able to change the sound of one drum
while the other drums stay on their original kit.
[Four-bar score](https://github.com/neume-lang/neume/blob/main/examples/book/foundations/02-first-track.neu) ·
[Microhouse in D Dorian](03-microhouse/index.md)
