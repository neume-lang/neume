# Extend and render the phrase

Sing `n R G` into the turn on Ga. The lowercase `n` is Ni in the lower
register. Follow the approach in the notation and recording in *The Raga
Guide*. [*The Raga
Guide*](https://music.arts.uci.edu/abauer/6.2/readings/Raga_Guide_Yaman.pdf) ·
[Darbar's Yaman guide](https://darbar.org/raga/yaman/)

The supplied `yaman_opening(framework)` gives the approach a movement of
its own. It also puts an ascent, a descent, and a return to Sa after the
opening. Listen for the turn on Ga, then go back a few notes and hear how
we came to it from below.

```sh
neume play examples/book/directional-yaman/pedagogical-opening.neu \
  --output yaman-opening.wav --seconds 15
```

In the fixed MIDI version, each written position takes the same amount
of time. The Rust example uses oscillator frequencies from the 22-step
model and gives some arrivals longer durations. It also adds glides and
a drone.

```sh
cargo test -p neume-book-tests --test directional_modal_tutorial \
  write_directional_modal_study_artifact -- --ignored --nocapture
```

In `target/book/directional-yaman-study.wav`, pick out the arrival at Ga
again. Compare the approach with the fixed MIDI version. To hear the effect of
intonation alone, keep the durations and drone fixed when you vary the
pitches.

[Complete Neume source](https://github.com/neume-lang/neume/blob/main/examples/book/directional-yaman/pedagogical-opening.neu) ·
[Rust renderer](https://github.com/neume-lang/neume/blob/main/crates/neume-book-tests/tests/directional_modal_tutorial.rs)
