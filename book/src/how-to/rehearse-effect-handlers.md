# Rehearse effect handlers with a MIDI knob

Start with a pulse and an echo. A dry sound leaves room for the next
entry. More feedback lets the same pulse carry across the gap. You can
give a performer that choice while keeping the feedback within a
range you have already heard in rehearsal.

Open a score from `examples/small/effects/`. For the MIDI examples,
change the quoted port under `input` to your controller or a virtual
port from your DAW or Max. Open the score in the TUI, press F5,
and send the specified CC. Run `:plugin-list repeats` to read the built-in
delay's current values and ranges. The numbers below are the mapped
MIDI values. The route scales them into each parameter's range. A
mapped feedback value of 95 becomes about 0.741 on this delay.

```console
neume-tui examples/small/effects/checked_delay.neu --audio-profile studio.toml
```

[Connect a MIDI input](route-midi-in.md) · [Check an audio profile](configure-duplex-audio.md)

## Give the echo a ceiling

In `checked_delay.neu`, `feedback` asks for the pedal position and
then asks `echo` to limit it. Its closed row `!{pedal, echo}` names
both requests. The handler in `capped` answers the second one.
`delay_cc` answers the first from MIDI, so the route's mapping has
an empty effect row.

Send 80 and then 127 on CC 74. The feedback mapping returns 80 and
95. Change `capped(95)` to `capped(60)` in `delay_cc` and send the same
messages. Both now give 60. Try a rehearsal value by changing
`read=fn() => cc` to `read=fn() => 42`. With the 60 ceiling in place,
each CC now sets the same feedback. Return the clause to `cc` when you
want the pedal to control it again.

[Checked rows and handlers](../reference/checked-effects.md#operations-and-effect-rows)

## Limit the finished calculation

Open `open_delay.neu`. Here `with_pedal` accepts a callback with
`!{pedal | rest}`. It handles `pedal` and passes the remaining row
to its caller. This callback still asks for `echo`. Its `shape`
clause resumes the callback, waits for its result, then applies the
ceiling to that result.

Add `+ 8` at the end of the `feedback` function, after `+ offset`.
Send 80 and 127 on CC 74. Expect 88 and 95. The cap still holds
because `cap_at` runs after `resume` has returned the finished value.
For a phrase with several adjustments, this puts the ceiling in one
place at the end of the calculation.

[Open rows](../reference/checked-effects.md#open-effect-rows) · [Resumptions](../reference/checked-effects.md#reusable-handlers-and-resumptions)

## Reuse the layers for a second knob

In `layered_delay.neu`, both knobs use `control_stack`. Each route
creates a scoped instance of `panel` and passes it to the same functions.
The inner layer handles `shape` and lists `:read` in its forwarding
record. The source layer supplies the CC value. When it resumes, the
inner layer is in place for the next request, which applies the cap.

Send 127 on CC 74 and 71. Feedback reaches 95 and mix reaches 110.
Lower the feedback ceiling to 80 in its `control_stack` call. Send
both CCs again. Feedback now reaches 80 and mix reaches 110. Turn up
mix for a louder short echo and use the cap to limit how much it
builds over successive repeats.

[Scoped instances](../reference/checked-effects.md#scoped-effect-instances) · [Forwarding](../reference/checked-effects.md#partial-handlers-and-forwarding) · [Instance parameters](../reference/checked-effects.md#instance-parameters) · [Handler stacks](../reference/checked-effects.md#composing-handlers)

## Read a live value through a preview

In `masked_delay.neu`, the preview has an inner meter value of 0 and a
second layer holding an offset. The callback carries the live reading
in its open effect tail, so it passes through the preview to the
MIDI stack. The explicit mask skips one preview layer to read the
offset. The last direct read sees the local zero.

Send 80 on each knob. The feedback route returns 88 and the mix
route returns 96. Replace `mask(dial, perform dial.read())` with
`perform dial.read()` in `preview`. Now the two direct reads both
return 0 and the routes both give 80. Restore the mask and change
the callback row to `!{dial | rest}`. Its read now takes the local
zero and the same CCs give 8 and 16. Use the open tail when the
callback should keep the reading supplied by its caller.

[Tunneling](../reference/checked-effects.md#tunneling-through-handlers) · [Masking](../reference/checked-effects.md#masking-a-layer)

## Audition a temporary reading

In `suspended_delay.neu`, `preview.local` takes `read_dial` as a
function value. The handler can call that function under a reading it
supplies. At CC 80, the clause sees 80 in the enclosing console
handler. It runs the callback with 88. After the clause resumes
`measure`, the next read takes the monitor's 24. Feedback receives
88 and the restored monitor value limits mix to 56. Change
`reading(24)` in `listen` to `reading(40)` and send 80 again. That
gives feedback 88 and raises the mix ceiling to 72.

Open `override_delay.neu` for a request-site preview. Here the
operation's `using shifted` runs the function at the request. It
reads the current value where the call appears and supplies a
temporary reading to the callback. Send 40 on CC 74 and 71.
Feedback uses the previewed 48. Mix previews 56, then the restored
reading of 40 limits it to 52. Change the `live + 12` limit in
`audition` to `live + 4`. Both routes now return 44 at CC 40.

[Computation arguments](../reference/checked-effects.md#computation-arguments) · [Elaborators](../reference/checked-effects.md#elaborators)

## Let a gesture carry state

Open `stateful_delay.neu` and send 40 twice on CC 74 to a fresh
session. The route starts at 0. Its handler answers the push with
the old level, resumes with new state, then answers the read with
that new level. The first message yields 8 and the second 16.
Sending 0 next brings it back to 8. The mapping returns each new
level as both the feedback value and the starting point for the
next event. Each message is a step, so a fast sweep crosses the same
distance in less time.

For a branch in a written phrase, render `branching_phrase.neu`.
Its two resumptions run the same cell with their own offsets.
One sounds two semitones above the cell and the other sounds five
above. Change `||` to `>>` in `duet` and render a second take.
Hear the two lines in successive bars.

```console
neume play examples/small/effects/branching_phrase.neu --output /tmp/branches.wav --seconds 5
```

To work in degrees, add `@root 'D4'`, `@scale :rast`, and
`@tuning :maqam_24edo` near the top of a copy of the score.
Put these definitions in place of `notes`. One branch now moves the
cell by two degrees and the other moves it by five, while both keep
their gap on the second pulse.

```neume
Pulse = axis(:attack, :gap, :turn, :arrival)
phrase(lift: Integer) = degree_grid(family(Pulse, 3 + lift, 0, 5 + lift, 6 + lift))
notes(base: Integer) = let interval = perform variation.pick() in let offset = perform variation.offset() in phrase(base + interval + offset)
```

[Handler state and multi-shot resumptions](../reference/checked-effects.md#handler-state) · [Degree families](map-rhythm-to-tuning.md)

## Check a mapping before accepting it

In `law_checked_delay.neu`, send CC 74 to move feedback toward the target
and scale the echo mix through a separate calibration curve. The
feedback law checks every pair of old level and incoming MIDI value.
The provider law compares the mapped mix at each adjacent MIDI pair.
The check report gives 16,384 cases for `slew.bounded_step` and
127 for `calibration.monotone`.

```console
neume check examples/small/effects/law_checked_delay.neu --types --json
```

In a copy, change `current + 8` to `current + 9` in `step_up` and
run the check on that copy. At old level 0 with input 9, the handler
gives 9 and the law expects 8. The difference tells you which
transition could put the echo outside the rehearsed response.

The separate `foreign_delay.neu` score uses the bundled range handler.
Send 127 on CC 74 and 71 to hear feedback reach 95 and mix reach 110.
Use the external calibration example to replace the range mapping
with a curve from another program. Its host prepares the score
with the supplied file and prints four mapped inputs. Try
`[n // 2 for n in range(128)]` for 0, 20, 32, and 63 at inputs
0, 40, 64, and 127. Generate `[127 - n for n in range(128)]`
to see the law reject the first downward step.

[Supply a curve from another application](https://github.com/neume-lang/neume/tree/main/examples/integrations/foreign-midi) · [Effect laws](../reference/checked-effects.md#effect-laws)
