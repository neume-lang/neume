# Programming with musical structures

Write the shape of an answer first. Give its intervals, entries, and
landing separate names. Then you can change its contour in a reprise or
give a performer control of its landing without redrawing every note.
[Worked language examples](../how-to/worked-language-examples.md)

## Intervals, contours, and pitch realization

A written pitch can be the final result of a chain of decisions. A
contour might rise one scale step, rise two more, then return. The
number of cents in each move depends on the pitch framework. Moving
the contour up two degrees preserves its motion in degree space.
Transposing by a fixed number of cents instead preserves the sizes
of the sounding intervals. These are different musical operations in
an unequal scale.

In the two-knob score, `interval_contour(anchor, 1, 2)` builds a
call that rises one degree and then two. The answer starts two
degrees higher and descends a degree twice. `Landmark` names the
resulting positions, and `pulse_map` decides when they sound.
`degree_grid` interprets the combined material in the score's chosen
frame. One written root anchors playback. The example uses the
supplied Rast frame with a 24-EDO tuning.
[Call and Weave score](https://github.com/neume-lang/neume/blob/main/examples/small/performance/call_and_weave.neu) ·
[Finite axes, maps, and families](../reference/finite-axes.md)

The same separation gives a tonal sequence a place to specify
diatonic motion and a chromatic sequence a place to specify fixed
semitone motion. A directional modal phrase can also give its
ascending and descending choices separate tables. The Yaman study
uses a frame and register-aware positions when approach direction
and the shape of a phrase matter. The frame supplies the available
positions, and the phrase chooses its path.
[Directional Yaman lessons](../tutorials/06-hindustani/index.md)

## Variation as a focused edit

A phrase record can carry a contour, a recurring bass figure, a
rhythmic placement, and performance settings. A lens specifies how to
read one part and how to replace it in the whole. In the lens version of
Call and Weave, composing `reply` with `field_lens(phrase.reply, :contour)`
reaches the reply's degree family. Applying `over` with `lift_degrees` keeps its
rhythmic placement, the call, and the other phrase settings available
for the next variation. [Lens score](https://github.com/neume-lang/neume/blob/main/examples/small/performance/lens_call_and_weave.neu)

A record field is the simplest case. A player can lift the answer
while repeating the same call. An orchestrator can replace a
distribution of parts while retaining the underlying material. With
nested parts, compose the focus on the phrase with the focus on its
reply to work at the same depth in a larger arrangement. An open
record row lets a function accept the phrase again after a collaborator
adds articulation, tuning, or instrumental metadata.

For a field lens, reading and putting the same value back gives the
original phrase. Reading after a replacement gives the replacement.
Two successive replacements give the same phrase as the last one
alone. These are the standard lens laws in the concrete case of a
record field. A one-way operation such as filtering a phrase has its
own musical guarantees.
[Transforms, lenses, and round-trip evidence](semantics/06-transforms-and-optics.md) ·
[Records and open rows](../reference/typed-definitions.md) ·
[Compositional lenses](../reference/compositional-lenses.md)

## Cycles, roles, and alternatives

An axis names positions. An index map can turn a cyclic schedule
of positions into a schedule of material. A family attaches each
piece of material to a position or role. This separates the same
three decisions made when a rhythmic cell is shifted, an accent
pattern is rotated, or several playing roles interlock around a cycle.

In the two-knob score, the sparse pulse and denser interlock read
the same contour at different positions. The Lift and Tuck answers
use the same raised degrees. Tuck moves the last landmark later to
leave space between the denser pulses. Changing the degree family
varies pitch structure. Changing the map varies placement. The
Balinese lessons use explicit polos and sangsih roles to investigate
how pitches and entrances are divided across interlocking parts.
[Balinese kotekan lessons](../tutorials/08-balinese-kotekan/index.md) ·
[Map a rhythm onto a tuning](../how-to/map-rhythm-to-tuning.md)

A variant names alternatives that may have different data. A
call, an answer, and a return could carry different kinds of
transform, while a module signature says what each movement supplies
to a larger work. Literal repetition and a fixed call-and-response
pair are small cases. Changing the response generator or parameterizing
a return gives an arranger more ways to reuse the form. Typed holes
mark choices still being worked out in the draft and give the
composer the type and names available at that point.
[Typed definitions and modules](../reference/typed-definitions.md)

## A landing and its placement

In the Yaman response study, the answer descends toward the tonic
through the supplied degree frame. One lens changes its landing to
leave the phrase open. A second shifts the later landmarks away
from the earlier attacks. These edits apply to different musical
structures even though both change the resulting response. Keeping
the destination degree independent of the map makes each choice
available in either timing. The introductory Yaman lessons model
phrase direction and articulation as additional decisions.
[Yaman response with lenses](https://github.com/neume-lang/neume/blob/main/examples/small/performance/yaman_lens_response.neu) ·
[Yaman lessons](../tutorials/06-hindustani/index.md)

## Repetition, sequence, and return

Repetition reuses the same phrase. A sequence applies a step to its
predecessor. In the guarded scan score, the step transposes by a whole
tone. At rehearsal you can select one statement, the four-step ascent,
or a rest. A higher-order function can supply a different step for
another passage. A module signature can require each arrangement to
supply its repeat count and a rule for inserting a break. A functor can
apply that rule to prepare a longer set from the same contract.
[Vary a phrase](../how-to/prepare-variations.md) ·
[Reuse a set length](../how-to/reuse-set-length.md)

## The same material under the hands

A performance macro names the gestures a patch accepts and the
results it can send. In a one-knob patch a gesture may simply scale
a level. In a two-knob patch one gesture can change how the other is
interpreted. The state describes what the ensemble is doing as the
performer moves between choices. In Call and Weave, the dense
interlock turns Lift into Tuck and reduces feedback. The same reply
gesture therefore responds to the space left by the current texture.

An effect handler gives a named request its local interpretation. A
written instruction such as reading the current control can take its
value from a rehearsal override, a stateful handler, or a calibration
supplied by the host. Effect laws can check a musical constraint on
those interpretations, such as a response remaining stable in the
middle of a knob's travel. During performance the prepared decisions
reach the native launcher and parameter routes. Sections and loops
retain the timing of the compiled music.
[Performance macro reference](../reference/declarations.md#typed-performance-macros) ·
[Play the two-knob score](../how-to/route-midi-in.md#play-a-shared-two-knob-macro) ·
[Effect laws](../reference/checked-effects.md#effect-laws)

In Downbeat Reply, the phrase and the source of the cue are separate
decisions. You can leave the same lens edits under a knob, sequence the
knob's values from a DAW, or patch an LFO into an audio interface. The
downbeat binding takes the current value at the start of a bar. This
gives the answer a place to begin when the performers share a cycle.
[Choose a reply with CV or MIDI](../how-to/route-cv-in.md)
