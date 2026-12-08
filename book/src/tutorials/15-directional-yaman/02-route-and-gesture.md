# Dwell on Ga

After Sa, go up to Ga, touch Ma tivra, and return to Ga. Specify a
`:dwell` around Ga so the package can check those positions. The label
`dwell.Ga` identifies the movement in the report.

Add `movement` and `route` to the import. Keep the `framework` and `sa`
bindings, then put the two movements in a route in the order we want to
hear them.

```neume
ga = position(7, register=0)
ma = position(11, register=0)

establish = movement([sa], kind=:establish, label='establish.Sa', reference='Sa', direction='', register_band='madhya')
dwell = movement([ga, ma, ga], kind=:dwell, label='dwell.Ga', reference='Ga', direction='', register_band='madhya')

opening = route([establish, dwell], name='yaman-dwell-study')
```

We'll look at `target_fixed_midi` and `fixed_midi()` on the next page.
For now, you can hear the route with the settings in this copy.

```sh
neume play examples/book/directional-yaman/02-dwell-on-ga.neu \
  --output yaman-dwell.wav --seconds 5
```

Sing along after the opening Sa and listen for Ga to begin and end the
turn.

[Previous, establish Sa](01-framework-not-scale.md) ·
[Next, check the movement](03-structure-and-diagnostics.md)
