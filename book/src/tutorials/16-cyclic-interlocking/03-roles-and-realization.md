# Assign the attacks and add a marker

Give A and B-flat to one player and B and C-sharp to the other. The
score specifies the phases each player takes as a *complementary role*.
When all four notes sound, the players alternate. The separate channels
let you inspect each part.

```neume
left = complementary_role([0, 2], channel=0, name='polos', velocity_denominator=10, velocity_numerator=9)
right = complementary_role([1, 3], channel=2, name='sangsih', velocity_denominator=1, velocity_numerator=1)
```

Put the gong in the *boundary plan* on its own channel. It can mark
phase zero while the first player sounds A.

```neume
gong = boundary_stroke(0, channel=4, level=2, pitch=62, role='cycle-gong', velocity=112)
markers = boundary_plan([gong])
```

The file passes `roles=[left, right]`, `boundary=markers`, and
the cycle and form to `ensemble_plan`. The `ensemble()` target uses
the whole plan when it generates the notes. In the first cycle you'll
hear A and B two pulses apart. Listen for the gong at the start of the
second cycle, where the B comes in one pulse after the A.

```sh
neume play examples/book/cyclic-interlocking/03-assign-roles.neu \
  --output four-pulse-ensemble.wav --seconds 6
neume inspect source-provenance examples/book/cyclic-interlocking/03-assign-roles.neu \
  --binding notes --detail expanded
```

In the report look for `neume.cyclic.complementary_role` for the two
players and `neume.cyclic.boundary_role` for the gong. Those are the
two kinds of assignments we just wrote.

[Previous, place two densities in a form](02-hierarchy-and-density.md) ·
[Next, hear the larger cycle](04-render-and-listen.md)
