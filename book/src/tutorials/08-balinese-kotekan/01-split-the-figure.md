# Split one figure between two voices

Write eight notes in order and have two players take turns. A *role
scheme* assigns the attacks, as in the [clave
exchange](../09-son-clave/04-inspect-the-onset-cell.md).

```neume
{{#include ../../../../examples/book/balinese/lesson-01-two-parts.neu:figure}}
```

To hear the unsplit version, use
`voice whole with synth :fm_marimba = figure`. Replace it with
the following two voices for the split version. A marimba plays polos
and a bell plays sangsih, with the two sounds panned slightly apart.

```neume
{{#include ../../../../examples/book/balinese/lesson-01-two-parts.neu:parts}}
```

Listen to just polos and try to sing the whole figure over it.
The spaces in polos are the positions assigned to sangsih,
beginning with the second note. Together they have all eight
attacks. This is one way of dividing the work. In Vitale's
examples you'll also find the two parts converging and
grouping attacks differently.
[Vitale, *Kotekan*](https://gamelan.org/wp-content/uploads/2025/08/v_4_2_Kotekan_the_technique_of_interlocking_parts_in_Balinese_music_Vitale.pdf)

```sh
neume play examples/book/balinese/lesson-01-two-parts.neu --output /tmp/lesson-01-two-parts.wav --seconds 3
```

## Full scores

- [Two Hands Around a Core](https://github.com/neume-lang/neume/blob/main/examples/book/balinese/01-polos-sangsih.neu)

[Try a scheme for four roles](02-four-roles-and-ngempat.md).
