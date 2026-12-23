# Drive neume from external MIDI input

To play Neume's `lead` bus from a keyboard, declare its MIDI port with
`input` and connect it to the bus with `route`.

For delay feedback and send levels in the browser, open
**Help → Open MIDI example**, press **Play** and choose **MIDI**.
Click **Learn** under **depth · space** and move one knob to control
both levels. [Map one knob to a performance macro](../reference/browser-runtime.md#map-one-knob-to-a-performance-macro)

## List available input ports

```console
neume midi list-inputs
```

Copy your keyboard's port name from the list. Substitute it for
`Arturia KeyStep` in the example. Neume matches each port whose name
contains the quoted text, ignoring case. Use enough of the name to
identify the intended port.

To send CC from a DAW or Max on macOS, enable the IAC Driver in Audio
MIDI Setup. Send on the IAC bus from the other app and select that same
bus as Neume's input. Run `neume midi list-inputs` again after enabling
the bus. Use the port exposed by your host or virtual MIDI driver on
other systems. [Set up an IAC bus](https://support.apple.com/guide/audio-midi-setup/transfer-midi-information-between-apps-ams1013/mac)

## Route notes and controllers

With a bus named `lead` in the score, add these two lines and start playback
with your usual audio profile.

```neume
input keys : midi 'Arturia KeyStep' channel 1
route keys -> lead
```

`keys` is the name we'll use for this input in the score. With `channel 1`
on the declaration, Neume hears events on that channel. If the keyboard uses
several channels, omit the channel qualifier to accept all of them.

To send the bottom octave to percussion and use a knob to change a filter,
replace the broad route with these filtered routes. Use the names from
your score.

```neume
route keys note 36..47 -> bus_kick
route keys cc 74 -> stab.'Cutoff'
route keys note 60 -> scene 2
```

A `note 60` filter selects MIDI note number 60, while `note 36..47` includes
both endpoints. `cc 74` selects control changes numbered 74. You can add
`channel K` to a note-range or CC filter. The target can be a bus, a quoted
host parameter, `command 'NAME'`, `scene N`, or
`launch track 'NAME' scene N`. [Input and route declarations](../reference/declarations.md#input--route-midi-input)

## Shape a controller range

For a direct connection, keep the routes above. When a knob needs a curve or a
limit, add a checked mapping to its parameter route. This example leaves the
lower half of the knob active and caps the upper half at 64.

```neume
cap(value: Integer) = if value > 64 then 64 else value
route keys cc 74 -> stab.'Cutoff' using cap
```

See [checked effect rows and handlers](../reference/checked-effects.md) for a
delay controller with a fixed soundcheck reading, a live pedal input, and a
reusable feedback limiter. Use a [stateful MIDI mapping](../reference/checked-effects.md#remember-state-between-controller-messages)
to limit how far feedback moves on each incoming message. To give two knobs
their own limits while sharing the controller logic, see
[composing handlers](../reference/checked-effects.md#composing-handlers).
Use the [masked delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/masked_delay.neu)
to add a trim layer while letting an open callback read from the live MIDI
source outside the preview stack.

Open the [temporary override score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/override_delay.neu)
to run a calculation at a temporary reading, then return to the incoming
value. Set `input knobs` to your controller or a DAW's virtual MIDI output.
Send CC 74 for feedback or CC 71 for mix. The TUI can recompile an edit to the
trim while the last valid mapping continues to run. See
[what the destination receives](../reference/integration-contracts.md#checked-effects-across-hosts).

To map the full travel of a knob into a smaller range, use the bundled MIDI
runtime provider. The [foreign delay score](https://github.com/neume-lang/neume/blob/main/examples/small/effects/foreign_delay.neu)
uses it for CC 74 on feedback and CC 71 on mix. Set `input knobs` to the
physical controller or a virtual port carrying MIDI from another application.
[Foreign handlers](../reference/checked-effects.md#foreign-handlers)

## Map two knobs to phrases and effects

Open [two_knob_phrases.neu](https://github.com/neume-lang/neume/blob/main/examples/small/performance/two_knob_phrases.neu)
and set the `macros` input to the port from your hardware controller, DAW,
or Max patch. Start the TUI with the output profile you use for playback.

```console
neume check examples/small/performance/two_knob_phrases.neu --types
neume-tui examples/small/performance/two_knob_phrases.neu --audio-profile studio.toml
```

Press F2 for the Improv grid and F5 to start. Let the four arranged
bars pass once. Run `:quantize 1` to cue later scene changes on the next
bar. Select `echoes` and press F9 to watch feedback and mix.

| Knob | Phrase | Delay |
| --- | --- | --- |
| CC 21, density | Starts the pulse or fills the gaps with quieter hits. Values 52 through 75 keep the current choice. | Adjusts feedback. |
| CC 22, reply | Starts the call or its raised answer. | Adjusts wet mix. |

The score builds both replies from one phrase record. `reply_of` reads
that field and `on_reply` applies a transform there. The open record type
lets the same function work with other phrase records that carry rhythm
or tuning settings. Add or edit a variation in the phrase definitions,
then put its section name in a route's scene bank. Keep the controller
numbers and destination routes together at the bottom of the score.

```neume
route macros cc 21 -> scene ['Pulse', 'Interlock'] using density
route macros cc 21 -> echoes.'feedback' using feedback
route macros cc 22 -> scene ['Call', 'Answer'] using reply
route macros cc 22 -> echoes.'mix' using wet
```

Send CC 21 values 25, 90, 64, and 25 in that order, leaving a bar
between messages. The scene changes from Pulse to Interlock at 90.
At 64 the scene choice holds. At 25 it returns to Pulse. The feedback
route follows its own curve on every message, including 64. Turn CC 22
from low to high to cue Answer and increase the wet mix.

Change the range in `feedback` from `18, 80` to `18, 55`. Check the
score again, then reload with Alt-r in the TUI. Send 90 on CC 21 to hear
Interlock with less feedback. `neume check --types` verifies that the density mapping keeps
both states in the dead band and the host calibration stays monotone.
[Effect laws](../reference/checked-effects.md#effect-laws)

## Play a shared two-knob macro

Open the [Call and Weave score](https://github.com/neume-lang/neume/blob/main/examples/small/performance/call_and_weave.neu).
Change `input knobs` to your controller or virtual port. In Improv mode,
start the transport and let the five arranged bars pass. Run `:macros`
to see the two gestures under `weave`. Use Alt-l to read the command log.
Set `:quantize 1` to cue the scenes at bar starts.

```neume
route knobs -> macro weave where
    cc 21 -> :density
    cc 22 -> :reply
    texture -> scene ['Pulse', 'Interlock']
    response -> scene ['Call', 'Lift', 'Tuck']
    feedback -> echoes.'feedback'
    wet -> echoes.'mix'
```

1. Send a low value on each CC to hear Pulse and Call. Raise CC 22 to
   100. Lift moves the answer up two degrees and gives it a long echo.
2. Leave CC 22 there and raise CC 21 to 90. Interlock adds attacks in
   the gaps. The same raised answer now plays as Tuck. Its last note
   falls later and the delay recedes.
3. Send 64 on CC 21. The density dead band holds Interlock and Tuck.
   Send 30 on CC 21 to return to Pulse and Lift without moving CC 22.

Each gesture updates one part of the state. The step uses both fields
to choose all four outputs. The scene lanes cue a launch when their
choices change. They use one-bar clips in this score. The parameter
lanes update on the incoming message even when a scene waits for the
launch grid.

Change `reply_lift=2` to `reply_lift=1`, then run
`neume check examples/small/performance/call_and_weave.neu --types`
and reload. Raise CC 22 to 64 or above and listen for the closer reply in
both textures. Controller assignments and destinations sit together
in the route at the bottom of the score.
[Programming with musical structures](../explanation/programming-and-composition.md) ·
[Typed performance macros](../reference/declarations.md#typed-performance-macros)

Add `on downbeat` to take the most recent CC once per bar. The same
macro can take a calibrated voltage. [Choose a reply with CV or MIDI](route-cv-in.md)

## Focus intervals and timing with lenses

The [lens version of Call and Weave](https://github.com/neume-lang/neume/blob/main/examples/small/performance/lens_call_and_weave.neu)
reaches inside the reply with separate lenses for the degree contour
and the map from pulses to notes. `raised` uses `over(intervals, ...)`
to move every sounding degree up two. `tucked` uses `set(placement, ...)`
on the raised phrase. Its contour is already in place.

Render the two prepared replies to compare their timing without a
controller. Both WAVs use the score's authored delay settings.

```console
neume play examples/small/performance/lens_call_and_weave.neu --scene Lift --no-loop --seconds 3 --output lift.wav
neume play examples/small/performance/lens_call_and_weave.neu --scene Tuck --no-loop --seconds 3 --output tuck.wav
```

Listen for the third note. Lift places it on pulse six and Tuck on
pulse eight. In `tuck_map`, swap the last `:crest` with the preceding
`:gap` to bring it forward by one pulse. Check the score with
`neume check examples/small/performance/lens_call_and_weave.neu --types --json`.
Render Tuck again and compare the gap between its second and third
notes. The third attack comes an eighth of the bar sooner.

Try the [Yaman response study](https://github.com/neume-lang/neume/blob/main/examples/small/performance/yaman_lens_response.neu)
with the same CC numbers. CC 21 chooses whether the descending
answer reaches the tonic or leaves the melody open one degree above.
CC 22 puts two extra pulses before the landing and increases the wet
mix. Raise CC 21 first to hear Leave open. Raise CC 22 while CC 21
stays high to hear Leave open late. Lower CC 21 while CC 22 stays
high to hear Resolve late. The supplied Yaman frame gives those
degree choices their pitch.

The four lens checks in each score cover the two parts of the phrase
and the two parts of the knob state. To see how a failed setter is
reported, try the edit in the lens reference.
[Check the lens laws](../reference/compositional-lenses.md#check-the-lens-laws)

## Runtime opening

If you want to give an existing score an extra input for one run, pass its
name and a substring of the port name to the CLI. The optional `@1` selects
channel 1. Add a route for this run with `--midi-route`.

```console
neume play piece.neu --audio-profile studio.toml \
  --midi-in 'keys=KeyStep@1' --midi-route 'keys -> lead'
```

## Inspect MIDI activity

In the TUI, press `Alt-Shift-M` and play a note. The monitor shows the source
port, channel, status, pitch, and velocity. If the note appears there and you
hear nothing, compare its channel and note number with the route filter, then
check that the target bus can play a note from the score.

[Route notes out to another instrument](route-midi-out.md)
