# Work through typed scores and live controls

Pick a musical change and open its score. Each guide gives the source,
an edit to try, and something to check or listen for. Work in a copy
when you want to keep a reference render.

## Write a phrase before assigning controls

| Try this | Score and guide |
| --- | --- |
| Draft a lead with a missing contour and an unfinished accent. Inspect the expected types and fill the two holes. | [Typed holes](../reference/typed-definitions.md#typed-holes) |
| Prepare one, four, or zero statements of a motif. A guard chooses the version. A scan builds a sequence whose entrances rise by a whole tone. | [Vary a phrase before playback](prepare-variations.md) |
| Add another field to a phrase record and keep using the same function. Supply a form through a module signature and build two set lengths with a functor. | [Reuse a set length across arrangements](reuse-set-length.md) |
| Return a transform from a function. Destructure the phrase data and use a tagged choice to decide how the answer enters. | [Arrange a phrase with typed choices](arrange-typed-phrases.md) |
| Move a landing between named pulses while its degree stays fixed. Use an indexed family when different positions carry different kinds of material. | [Map a rhythm onto a tuning](map-rhythm-to-tuning.md) |
| Compose a lens down to the reply's contour and another down to its timing. Check what happens when you read a part back after an edit. | [Call and Weave and the Yaman response](route-midi-in.md#focus-intervals-and-timing-with-lenses) |

Render a prepared score without an audio or MIDI device. For instance,
this command plays both written replies in Downbeat Reply. Use the live
guide below when you want a controller to choose the replies.

```console
neume check examples/small/performance/downbeat_reply.neu --types
neume play examples/small/performance/downbeat_reply.neu --output reply.wav --seconds 5
```

## Decide how a control is read

The delay scores share a setup. Set the MIDI port and move the CC named
in the score. Run the branch example offline to hear the two responses
produced by resuming the same phrase twice.

| Try this | Worked section |
| --- | --- |
| Declare an operation and a checked row. Read a knob through an inline handler, then reuse a handler with an open row and an explicit resumption. | [Rehearse effect handlers](rehearse-effect-handlers.md) |
| Keep the previous controller choice through a dead band. Compare it with the two phrase continuations from a multi-shot handler. | [Let a gesture carry state](rehearse-effect-handlers.md#let-a-gesture-carry-state) |
| Give two knobs independent scoped instances. Use the same instance-parameterized stack, with forwarding for the operations an outer layer leaves to an inner one. | [Reuse the layers for a second knob](rehearse-effect-handlers.md#reuse-the-layers-for-a-second-knob) |
| Compare the value a function sees through a local handler with the value you get after explicitly masking a layer. | [Read a live value through a preview](rehearse-effect-handlers.md#read-a-live-value-through-a-preview) |
| Run a suspended callback under a temporary reading. Apply an elaborator at the request site, then resume the outer calibration. | [Audition a temporary reading](rehearse-effect-handlers.md#audition-a-temporary-reading) |
| Load a calibration curve from a host. Check adjacent values with an effect law, then try a descending curve and read the counterexample. | [Runtime providers](../reference/integration-contracts.md#runtime-providers) · [Effect laws](../reference/checked-effects.md#effect-laws) |

## Put the choices on stage

- In **Call and Weave**, CC 21 thickens the pulse and CC 22 raises the
  reply. Turning both up lets the macro delay the last entry and shorten
  the echo. The state is shared by the gestures in one route block.
  [Play a shared two-knob macro](route-midi-in.md#play-a-shared-two-knob-macro)
- In **Downbeat Reply**, an ES-9 LFO or a MIDI knob feeds the same
  gesture. Change the source in the route block at the bottom of the
  score. The downbeat takes the latest value and starts the selected
  reply. The TUI shows the capture level and gesture value in `:macros`.
  [Choose a reply with CV or MIDI](route-cv-in.md)

To send those controls from another application, use a virtual MIDI port.
Use the host's transport or clock integration alongside the route when
the two applications need to play together.
[Connect a host or device](../reference/integration-contracts.md#perform-with-midi-or-cv)

## Bring a score forward

Preview the migration of an existing score before writing a copy. The
source and target grammar revisions identify the parser used at each
step. Then parse or render each version with its compiler to check the result. [Migrate score source](migrate-source.md)
