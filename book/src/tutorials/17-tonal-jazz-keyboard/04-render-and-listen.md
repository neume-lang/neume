# Add a melody and listen

Add the opening of the *Afterglow* melody above the keyboard. Give the
melody four evenly spaced attacks in each bar.

```neume
bus lead : synth 'fm_epiano'
let melody = pattern [
    "74 77 81 84"
    "83 81 79 76"
    "76 79 83 81"
]
voice head on lead = melody
```

```sh
neume play examples/book/tonal-jazz-keyboard/04-add-melody.neu \
  --output cadence-with-melody.wav --seconds 7
```

The melody ends bar two on E and repeats it on the next downbeat, where
the bass moves to C. Comment out `head` to hear that bass entrance
clearly, then restore the melody and follow the same entrance under E.

## Listen to Afterglow

In the 24-bar listening example, the opening cadence recurs with
variations. There's also a ride pulse and a pedal hi-hat. Find the
cadence by listening for the bass movement you already know, then
see what the melody and the kit do the next time you hear it.

```sh
cargo test -p neume-book-tests --test tonal_jazz_tutorial \
  write_tonal_jazz_study_artifacts -- --ignored --nocapture
```

Open `target/book/afterglow.wav`. If the keyboard and melody are
hard to distinguish, open `target/book/afterglow.mid` in a DAW and
separate the parts by channel. Give the melody a different instrument
and follow it through the return to C at the end.
[Smithsonian Jazz Oral History Program](https://americanhistory.si.edu/explore/projects/smithsonian-jazz/collections-and-archives/smithsonian-jazz-oral-history-program)

[Complete Rust source](https://github.com/neume-lang/neume/blob/main/crates/neume-book-tests/tests/tonal_jazz_tutorial.rs) ·
[Next, constrain independent lines in the SATB study](../18-satb-counterpoint/index.md)
