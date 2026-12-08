# Add an episode and a cadence

After the bass entry, bring the soprano back with a descending figure
before it plays the subject again. The passage between those two entries
is the *episode*.

Go back to the three-voice file and add the episode above the voices.

```neume
let episode = pattern [
    "[a5 g5] [e5 d5] [c5 b5] [a5 g5]"
    "e5 d5 c5 b4"
    "[c5 b4] [a4 g4] e4 e4"
    "g4 b4 d5 e5"
]
```

Append `>> rest(4) >> episode >> subject` to the soprano and set `@bars`
to `20`. Counting from zero, the soprano's rest starts at bar 8, the same
place the bass comes in. Listen for the descending notes at bar 12 and
the opening A of the subject at bar 16.

Try following that return with a four-bar cadence of your own. When I'm
working out an ending like this, I leave a little space after the last
note so I can hear how the phrase sounds once the other parts have stopped.

The full study adds counterpoint around the episode and puts one reverb
send in the mix. You can look at the transformed notes in the MIDI export,
then hear them with the reverb in the WAV.

```sh
neume play examples/book/fugue/04-complete-fugue.neu --output fugue.wav --seconds 63
neume export -i examples/book/fugue/04-complete-fugue.neu -f midi -o fugue.mid
```

If you want to see the soprano in notation, export to LilyPond with
`--track-name soprano`. The direct LilyPond export takes one voice at a time.
[Complete fugue source](https://github.com/neume-lang/neume/blob/main/examples/book/fugue/04-complete-fugue.neu) ·
[Export modes](../../reference/file-formats.md)
