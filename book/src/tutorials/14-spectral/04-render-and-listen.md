# Hear the longer process

*Inharmonic Breath* has six partials and four retuning points. Listen
for the lowest partial first and use it as a reference for the moving
pitches above it.

## Hear the opening

```sh
neume play examples/book/spectral/inharmonic-breath.neu \
  --output inharmonic-breath-fixed.wav --seconds 8
```

The fixed notes are 45, 47, 49, 51, 52, and 55. We hear each of them
through a synth preset with a spectrum of its own. If you're trying to
pick out an individual note, play the same pitch alone and then go
back to the chord.

## Hear the retuning

For the moving version, run the Rust listening example from the checkout.
It plays six sine waves and interpolates between control points on a
log-frequency scale. Thus a halfway point is halfway in cents.

```sh
cargo test -p neume-book-tests --test spectral_tutorial \
  write_spectral_study_artifacts -- --ignored --nocapture
```

Open `target/book/spectral-study.wav`. With the lowest component as your
reference, follow the second as it goes from `2/1` through `63/32` to
`5/4` and back to `2/1`. The example also writes
`target/book/spectral-12edo-approximation.mid`, the fixed opening for a
patch of your choice. If you're comparing tuning by ear, play the two
versions with the same waveforms and amplitudes. Otherwise, some of
what you'll hear comes from the instrument you choose.

Move the first changed point later in the Rust example and render it
again. Compare how clearly you can follow the partial when it takes
longer to reach the same ratio.

[Complete Neume source](https://github.com/neume-lang/neume/blob/main/examples/book/spectral/inharmonic-breath.neu) ·
[Rust renderer](https://github.com/neume-lang/neume/blob/main/crates/neume-book-tests/tests/spectral_tutorial.rs)
