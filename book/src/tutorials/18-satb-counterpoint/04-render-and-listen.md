# Shape the longer study for listening

*Evening Canticle* places sixteen harmonic positions over eight bars.
The source anchors every pitch except four in the alto. At those
positions, the package supplies a note that fits the lines on either
side.

```sh
neume play examples/book/satb-counterpoint/evening-canticle.neu \
  --output evening-canticle-plain.wav --seconds 31
```

At 72 BPM, the first four-bar phrase ends about 13 seconds in. Can
you follow the descending soprano and hear where the bass goes at
the same time? In the second phrase, listen for the high A before
the soprano comes back to C.

The Rust renderer keeps the pitches, shortens the notes at the first
cadence, and lets the last chord ring. It gives the four voices distinct
levels and stereo positions.

```sh
cargo test -p neume-book-tests --test satb_counterpoint_tutorial \
  write_satb_counterpoint_artifacts -- --ignored --nocapture
```

Open `target/book/evening-canticle.wav` and compare the first cadence
with the one you just heard. If you'd like to hear the alto by
itself, import `target/book/evening-canticle.mid` and solo its
channel in your DAW. Then put the other voices back and see if you
can still follow the same line.

[Complete Neume source](https://github.com/neume-lang/neume/blob/main/examples/book/satb-counterpoint/evening-canticle.neu) ·
[Rust renderer](https://github.com/neume-lang/neume/blob/main/crates/neume-book-tests/tests/satb_counterpoint_tutorial.rs)
