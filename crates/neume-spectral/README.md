# neume-spectral

Use `PartialSpectrum` to store exact ratios and their amplitudes.
A retuning trajectory records when a partial moves, for example from
5/4 to 6/5. The target instrument may approximate those ratios.
`PrimeBasis` and `LatticeSonority` represent ratios as exponents of primes.

Here we let a partial move from 5/4 to 6/5 while keeping the
reference partial at 1/1, then ask for a MIDI approximation.

```neume
use org.neume.ratio_spectral exposing [ratio, partial, partial_spectrum, retuning_point, retuning_trajectory, realization_plan, with_retuning, midi_approximation]
one = ratio(1, over=1)
third = ratio(5, over=4)
fundamental = partial(one, index=1, amplitude=one)
upper = partial(third, index=3, amplitude=ratio(1, over=2))
spectrum = partial_spectrum([fundamental, upper])
origin = retuning_point([one, third], tick=0)
arrival = retuning_point([one, ratio(6, over=5)], tick=1920)
path = retuning_trajectory([origin, arrival])
plan = realization_plan(spectrum, reference_midi=57) |> with_retuning(trajectory=path)
events = realize(plan, with=midi_approximation(), seed=57)
```

The fixed-MIDI result retains the exact source ratios and signed
approximation errors. For a target that can bend continuously,
the package has a distinct realization. The tutorial shows where
to pick a target and what part of the source it can preserve.
This package is included in Neume's standard assembly.
[Spectral tutorial](../../book/src/tutorials/14-spectral/index.md) ·
[Realization tests](tests/realization.rs) ·
[Verification limits](../../book/src/explanation/verification-limits.md)

[MIT license](../../LICENSE)
