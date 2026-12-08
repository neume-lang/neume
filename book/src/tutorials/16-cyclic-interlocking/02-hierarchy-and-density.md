# Place two densities in a form

Play two of the four attacks on the first pass and all four on the
second. Both passes take the same four pulses. Each section gives the
*density* as a fraction of the original number of attacks.

Import `density_level`, `cycle_section`, and `cycle_hierarchy`. Take
out the literal voice and add these bindings. For each section we
supply a density and the number of cycles for which to use it.

```neume
half = density_level(1, name='half-density', over=2)
full = density_level(1, name='full-density', over=1)
enter = cycle_section(half, cycles=1, name='entry')
flower = cycle_section(full, cycles=1, name='full-interlock')
form = cycle_hierarchy([enter, flower], label='four-pulse-study')
```

```sh
neume expand examples/book/cyclic-interlocking/02-two-densities.neu
```

Set `enter` to two cycles and the full section starts on pulse nine,
with its attacks at phases 0 through 3. Restore one entry cycle for the
two-bar version.

[Previous, mark four pulses](01-pointed-cycle.md) ·
[Next, assign the attacks](03-roles-and-realization.md)
