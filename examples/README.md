# Find a Neume example

Build the first four-bar track one part at a time in the book, then
compare your version with the complete score. For a longer piece,
play the D Dorian microhouse arrangement or the movements of *Night
Axis*.
[Book scores](book/README.md) ·
[Short first track](book/foundations/02-first-track.neu) ·
[Compositions](compositions/README.md)

Use the small examples to look up a declaration. Check syntax and
imports with `neume parse --json`. Without `--json`, the command
also tries to schedule the result. Some examples deliberately include
valid expressions that produce a diagnostic when scheduled.

```sh
neume parse examples/small/voices/voice_simple.neu
neume parse examples/small/voices/voice_simple.neu --json
```

For a source edit and an expected result for each typed score and live
control, use the book's [worked language examples](../book/src/how-to/worked-language-examples.md).

## Isolate one part of the language

| What you're writing | Small examples |
| --- | --- |
| Tempo, tuning, click, count-in, and MIDI clock | [Directives](small/directives/) · [Tempo ramp](small/directives/tempo_ramp.neu) |
| A synth, plugin, or device route | [Buses](small/bus/) · [Channel and bus attributes](small/bus/bus_attrs.neu) |
| A pattern with a destination | [Voices](small/voices/) · [Written pitches](small/voices/pitch_atoms.neu) |
| A fixed arrangement or a launchable loop | [Sections and loops](small/sections/) · [Arrangement with loops](small/sections/section_and_loops.neu) |
| Two performance knobs for phrase selection and delay | [Two-knob phrases](small/performance/two_knob_phrases.neu) · [One-knob law-checked delay](small/effects/law_checked_delay.neu) |
| A shared-state macro for interval contours, rhythmic placement, and effects | [Call and Weave](small/performance/call_and_weave.neu) |
| Calibrated CV or a MIDI CC shaping a phrase on each downbeat | [Downbeat Reply](small/performance/downbeat_reply.neu) |
| Checked lenses for degree contours, response endings, and pulse maps | [Call and Weave with lenses](small/performance/lens_call_and_weave.neu) · [Yaman response study](small/performance/yaman_lens_response.neu) · [Two Landings](small/performance/arrival_lens.neu) |
| A reusable transform or bridge | [Transforms](small/transforms/) · [Pattern input and pipeline](small/transforms/transform_short_in.neu) |
| A group, send, control surface, or MIDI input | [Routing](small/routing/) · [Send and return](small/routing/send_decl_route.neu) |
| Interpretations of pitch or rhythm and imported vocabulary | [Theory and imports](small/theory/) · [Modules](modules/README.md) |
| Movement of a synth or mixer parameter | [Modulation and automation](small/mod-and-automation/) · [Ramp expression](small/mod-and-automation/automate_expr.neu) |
| A name, value, branch, or weighted choice in an expression | [Expressions](small/expressions/) · [Weighted choice](small/expressions/weighted_choice.neu) |
| Read a MIDI control through a handler | [Inline handler](small/effects/checked_delay.neu) · [Open rows and resumptions](small/effects/open_delay.neu) |
| Carry state or branch a phrase | [Stateful delay](small/effects/stateful_delay.neu) · [Multi-shot phrase](small/effects/branching_phrase.neu) |
| Share or bypass layers of a control reading | [Shared stack](small/effects/layered_delay.neu) · [Tunneling and masking](small/effects/masked_delay.neu) |
| Run a computation under a temporary controller reading | [Suspended callback](small/effects/suspended_delay.neu) · [Request-site elaborator](small/effects/override_delay.neu) |
| Check a provider's calibration table | [Built-in provider](small/effects/foreign_delay.neu) · [External curve](integrations/foreign-midi/README.md) |
| Compose with a guard and a sequence of transformations | [Guarded scan](small/voices/guarded_scan.neu) |
| A new record, cue, scene, or scope | [Structure declarations](small/structure/) · [Cue and handler](small/structure/cue_demo.neu) · [Typed variations](small/structure/typed_variations.neu) · [Phrase choices](small/structure/phrase_choices.neu) · [Indexed rhythm and tuning](small/structure/indexed_tuning.neu) · [Indexed form](small/structure/indexed_form.neu) |
| A drum kit or percussion voice | [Drum examples](small/drums/) · [Per-voice modulation](small/drums/drums_per_voice_mods.neu) |

Run `neume check examples/drafts/typed-holes.neu --types` to inspect the
two holes before filling them. [Draft score](drafts/typed-holes.neu)

## Try a musical operation

Play the row example and compare the same operations in 24-EDO.

| To hear or inspect | Scores |
| --- | --- |
| Pulse placement and grouping | [Aksak](aksak.neu), [clave](clave.neu), [colotomy](colotomy.neu), [Euclidean 5 in 16](euclid_5_16.neu), [teental theka](theka_teental.neu) |
| How parts fit inside a pulse | [Interlocking](kotekan.neu), [displaced groove](groove_dilla.neu), [phase process](piano_phase.neu), [density in a cycle](book/javanese/lesson-02-density.neu) |
| Frames and articulation | [Dorian](modal_dorian.neu), [Rast](modal_rast.neu), [Yaman](modal_yaman.neu), [ornament model](gamaka.neu) |
| Transformations and figuration | [Tonal walk](gis_walk.neu), [walking bass](walking_bass.neu), [row operations](row.neu), [row operations in 24-EDO](row_24edo.neu), [modular sieve](sieve.neu) |
| Selecting and checking possible notes | [Contour objective](objective_contour.neu), [constraint solving](solve.neu), [refinement chain](refinement_chain.neu), [parallel-fifths diagnostic](parallel_fifths.neu) |

## Send a score to another host

Try *Cycle Flower* or *Yaman in Teental* in a DAW, Max, JUCE,
or VCV Rack. The Pure Data and SuperCollider examples show OSC
in both directions, while the Prophet-5 fugue uses an installed
VST3. Follow the instructions for the host and audio device you
have. If you're working in a browser, the two Chromium examples
give you runnable tests for the renderer and storage.
[Integration examples](integrations/README.md) ·
[AudioWorklet renderer](audio-worklet/README.md) ·
[Browser storage](browser-storage/README.md)

## Reproduce a regression check

The parser smoke score exercises many declarations in a single file.
The files in `golden/` pair scores with reference audio. To check a
change to send effects, render `synth_with_send.neu` and compare it
with `synth_with_send.wav`.
[Parser smoke score](smoke/full_surface.neu) ·
[Reference renders](golden/)
