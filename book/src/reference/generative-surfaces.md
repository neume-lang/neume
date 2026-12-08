# Generative music surfaces

Use the functions here to generate a cycle, split a pattern into roles,
or realize a melody under a modal frame. The tables give their arguments
and defaults.

## Cycle and onset generation

| Surface | Signature | Registry or carrier | Result |
| --- | --- | --- | --- |
| punctuation | `punctuation(:name, strength=1.0)` | `PUNCTUATIONS` | stroke-labelled `Pattern<MidiEvent>` |
| explicit hits | `hits([phases], pitch=:name, velocity=V, steps=N)` | named stroke / drum resolver | cyclic onset pattern |
| Euclidean rhythm | `euclid(k, n, rot?, note?, vel?)` | `OnsetSet<n>` realization | maximally even cyclic onset pattern |
| onset mask | `onsets(mask, note?, vel?)` | bit mask with `N <= 64` | cyclic onset pattern |

Call `punctuation` directly to build a pattern. Its `strength` defaults
to `1.0`. Give `hits` one-based phase numbers. Its `steps` defaults to
the active meter's pulse count. Use `onsets` to supply a Boolean mask. Euclidean `rot` defaults to
`0`. Optional note and velocity values use the registered defaults when
omitted.

Punctuation names used by the tutorials include:

| Name | Intended model |
| --- | --- |
| `theka_teental` | sixteen-matra teental stroke cycle with khali substitution |
| `colotomy_gendhing` | multi-level colotomic cycle |
| `son_clave_3_2` | 3-2 son-clave timeline |
| `son_clave_2_3` | 2-3 son-clave timeline |
| `usul_aksak_9_8` | named nine-eighth punctuation |
| `iqa_maqsum` | sourced eight-slot Maqsum skeleton with dum and tak roles |

## Complementary roles

```text
voices from SOURCE using roles :SCHEME
  role :ROLE [as VOICE] on TARGET
  ...
```

The scheduler resolves `SCHEME` in the role-scheme registry and compiles each
selected role into the existing interlock transform. The source is evaluated once.
Schemes used by the book:

| Scheme | Roles |
| --- | --- |
| `kotekan_polos_sangsih` | `polos`, `sangsih` |
| `kotekan_empat` | `polos_a`, `sangsih_a`, `polos_b`, `sangsih_b` |

Each output is a projection of the same input pattern. Combining all roles
reconstructs the scheme's occupied phase set when the scheme is complete.

## Density and structural transitions

| Surface | Signature | Behavior |
| --- | --- | --- |
| laya | `laya(numerator=N, denominator=D)` | exact rational density action |
| transition | `transition(:profile, :logical_role)` | bind a voice into one coordinated structural change |

`laya` is one local density action. A structural-transition profile can
coordinate staged `laya` actions with shared tempo flow, role entry or
withdrawal, punctuation behavior, leadership cues, and retained provenance.
Both reuse the existing pointed cycle, and density changes keep its anchor
fixed.

## Modal frames

| Surface | Signature | Behavior |
| --- | --- | --- |
| active-frame degree | `^N` in mini notation | resolves the Nth degree through `@scale`, `@root`, and `@tuning` |
| explicit quantization | `quantize(:frame)` | maps absolute pitches to the nearest directed frame degree |
| directed walk | `mode_walk(:frame, steps=N, step=1, seed=...)` | constructs a seeded traversal of ascent/descent carriers |

`steps` controls output density and `step` defaults to `1`. A missing explicit
seed is derived from `@seed` and the stable composition path. Set `seed=`
on a local branch to choose a separate stream.

Frame names used by the book:

| Frame | Tuning key | Structural vocabulary represented |
| --- | --- | --- |
| `rast` | `maqam_24edo` | tonic, shahed, ghammaz, named ajnas |
| `yaman` | `sruti_22` | ascent, descent, vadi, samvadi, characteristic motion |

The tuning key selects how Neume realizes the frame for playback.

## Ornament realization

```text
ornament(:family, [tuning?], positional..., keyword...)
```

Built-in families:

| Family | Main parameters | Output |
| --- | --- | --- |
| `kampita` | `depth`, `rate` | host note plus oscillating continuous curve |
| `jaru` | `depth` | smooth directed glide into host |
| `meend` | `depth` | smooth directed glide away from host |
| `murki` | `depth` | fast three-note cluster |
| `kan` | `depth`, `fraction` | grace touch into host |
| `trill` | `depth`, `repeats` | host and upper-neighbor alternation |
| `turn` | `depth` | upper, host, lower, host |
| `mordent` | `depth` | host, lower, host |
| `sigimsae` | `depth`, `rate`, `release` | vibration and release slide |
| `ma` | duration parameters | shortened host and timed silence |

The scheduler stores generated pitch gestures separately from notes, realizes
them against explicit built-in synth capabilities, and retains stable
realization evidence beside the generated pitch bends. MIDI and MPE output can
realize the same target-independent gesture against their own declared
capabilities. See [Continuous pitch gestures](./pitch-gestures.md).

## Stochastic carrier walks

```text
walk name over :recipe
    from start
    step { value:weight, ... }
    [bounds lower..upper reflect|clamp]
    every numerator/denominator
```

The walk resolves a typed GIS or groupoid recipe, builds an exact finite
`Mass`, and produces a reproducible trajectory from the composition seed
path.

The tutorials use these three kinds of walk.

- scalar EDO pitch recipes;
- coordinate lists for free-abelian just-intonation recipes;
- PLR triads through the PLR groupoid.

Coordinate-valued free-abelian walks do not accept scalar bounds.

## Constraint search and refinement

| Surface | Purpose |
| --- | --- |
| `solve ...` | materialize a finite-domain score CSP |
| `minimize ... using ...` | select an objective optimizer |
| `solve_chain(...)` | refine a skeleton through registered hierarchical stages |
| `solve live horizon ...` | register an anytime stream for live scheduling |

Search-plan names resolve through the genre plan registry. The runtime keeps
the frozen prefix immutable while background workers improve the future
horizon.

## Inspection

Use the CLI registry surfaces:

```text
neume recipes --axis modal-frames list
neume recipes --axis groove list
neume genres punctuations list
neume genres role-schemes list
```

Use `neume inspect FILE.neu` to see the scheduled result of a complete
program.

## Implementation boundaries

| Layer | Primary modules |
| --- | --- |
| algebra and laws | `neume-cat::instances`, `neume-cat::theories` |
| tradition data | `neume-genres` |
| generic transformations | `neume-transform` |
| recipe bridges | `neume-recipe` |
| syntax and scheduling | `neume-dsl` |
| streaming and live control | `neume-rt`, `neume-live`, `neume-tui` |
| search | `neume-solve` |

See [Representing musical traditions](../explanation/representing-traditions.md)
for the rationale behind these boundaries.
