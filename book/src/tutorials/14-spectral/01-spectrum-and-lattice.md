# Enter two partials

Make one sine wave at 110 Hz and another at 165 Hz with half its
amplitude. In a *partial spectrum*, each component has an index, a
frequency ratio, and an amplitude ratio. The upper wave's ratios are
`3/2` and `1/2`.

Save this as `two-partials.neu` or open the copy in the checkout.

```neume
{{#include ../../../../examples/book/spectral/01-two-partials.neu}}
```

```sh
neume expand examples/book/spectral/01-two-partials.neu
```

`frequencies` lists the frequency ratios in index order. Change the
amplitude of `upper` to `ratio(1, over=3)` and its frequency stays at
165 Hz. The next lesson uses the index to select the partial to retune.

You may also see `3/2` written as a position in a *ratio lattice*. One
step along the factor 3 and one step back along the factor 2 gives that
ratio. Here it's enough to give the numerator and denominator directly.
[Spectral types and operations](../../reference/structural-system.md) ·
[Next, retune the upper partial](02-retuning-trajectory.md)
