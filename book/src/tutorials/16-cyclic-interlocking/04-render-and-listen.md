# Hear the larger cycle

Divide each of the four pulses into four 120-tick phases. The players
now have sixteen slots over the same bar, in two groups of eight. The
longer example runs three cycles at half density, six at full density,
and three more at half density.

```sh
neume play examples/book/cyclic-interlocking/cycle-flower.neu \
  --output cycle-flower.wav --seconds 30
```

At 96 BPM the bar takes 2.5 seconds. Listen for the gong at 7.5 seconds,
when the full-density pattern enters. Compare the previous bar and see
in which one you find the gong more quickly. Try a second marker at the
midpoint and listen again.

## Hear the paired audio target

The Rust example gives each interlocking part two synth voices with
slightly different tuning. If you've heard two sustained notes that
are close in frequency, you may recognize the change in amplitude
called *beating*. The Smithsonian essay describes beating in an
instrument ensemble. [Smithsonian essay](https://asia.si.edu/research/essays/baumbusch/)

```sh
cargo test -p neume-book-tests --test cyclic_interlocking_tutorial \
  write_cyclic_interlocking_study_artifacts -- --ignored --nocapture
```

Open `target/book/bronze-flower.wav` and stay with the gong through
one full-density cycle. You can hear a slower core part and the paired
voices in this render. To check where the interlocking assignments
came from, inspect the Neume version as you did for the four pulses.

[Complete Neume source](https://github.com/neume-lang/neume/blob/main/examples/book/cyclic-interlocking/cycle-flower.neu) ·
[Rust renderer](https://github.com/neume-lang/neume/blob/main/crates/neume-book-tests/tests/cyclic_interlocking_tutorial.rs)
