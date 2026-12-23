# Browser runtime

The WebAssembly compiler parses and schedules a Neume score in the browser.
The renderer reads event batches, and the storage fixture shows how to
restore the project revision that produced those events after a reload.

## Try a local workbench

The workbench preview compiles your draft in a worker and plays a short
loop with built-in instruments and effects. Your draft lives in this browser, and you can download
a copy as a score file.
[Build and try the first browser loop](https://github.com/neume-lang/neume/tree/main/examples/workbench)

When a newer build is ready, **Reload to update** saves your draft and opens
the update. You can finish a take before selecting it. Offline startup uses
the last installed build.

### Launch changes on the beat

Press **Play** to start. While the loop plays, change a few degrees in the
answer and press **Play** again or use Ctrl/Command+Enter. The Transport
pane shows the playing revision and its current bar and beat. Once the
new audio is ready, it starts from the beginning on the next boundary.
The default is **1 bar**. The grid follows the sounding loop's meter or
cycle and tempo.

The **Launch** menu offers 2, 4, or 8 bars, a half bar, a beat, and beat
divisions down to 1/8 beat. Use **1/3 beat** for triplets or **Immediate**
to start as soon as the audio is ready. With **4 bars** selected, the
boundaries are at the starts of bars 5, 9, 13, and so on, even if the
score itself loops every bar. The transport keeps counting through
repeats and edits until you press **Stop**.

For a queued revision, Transport shows the destination bar and beat and
counts down in seconds. A triplet launch can show **Bar 3 · beat 2 + 1/3**.
The position and countdown clear when you stop playback.

The choice applies to your next submission and is saved in this browser.
Another playable submission can replace the queued revision before the
handoff. **Check** only validates the draft. A rejected edit leaves the
playing loop and any prepared launch in place. **Stop** clears both.

### Complete a score while you type

Suggestions appear beside the cursor. Use ↑ and ↓ to read the explanation
of another item and Tab or Enter to insert it. Escape closes an open list.
Press Tab or Alt+/ on an empty value to see what fits there. Click
**Shortcuts** or press Alt+Shift+/ to look up the keys.

In the example, replace the value after `@scale` with a colon and press Tab.
The list shows the score's built-in modal frames. Type `ya` to find Yaman.
Each entry describes its degree set and pitch table. Do the same after
`@tuning :` to inspect the available tables. The editor quotes names that
begin with a digit when inserting them. Check the score, then play the
new revision.

Completion reads the same grammar as **Check**. Try `module Contours ex`
to see `extends` and `exports`, or type `^` in a quoted pattern to see
relative degrees. In a type annotation, the list offers familiar shapes
such as `Pattern`, `Function`, `Lens`, and `Family`. After `perform`, it can
show the operations declared in the score.

Inside `percussion hybrid = kit { ... }`, the workbench suggests stroke
names on the left and individual drum presets on the right. The kit plays
the same pattern with the sounds you assigned to those strokes.
[Configure a kit](./bus-targets.md#configure-a-kit)

#### Complete arguments and audio effects

Place the cursor inside `color()` and press Tab. The first suggestion
inserts a pitch collection and a probability. Inside the brackets, the
menu suggests MIDI keys. After the comma that follows the list, it
suggests probabilities and explains the active argument. This also works
inside an unfinished nested call such as `compose(color([60], 0.25), …)`.

Use `fx lead : ` to browse inserts or `send room : ` to browse send-return
effects. After the name, complete a parameter such as `feedback` for
audio delay or `decay_s` for reverb. The menu reads the same parameter
names, ranges, and defaults as the native audio host. In a voice pipeline,
`delay(1, :beats)` shifts the events. In a bus projection,
`delay(time_l_s=0.375, feedback=0.4)` adds echoes to the audio.

#### Hear an insert and a send

Open `echoes-and-room.neu` in the Workbench and press **Play**. The kick
marks the downbeat. The delay insert makes the answering snare and hi-hat
echo at different times on the left and right. The `room` return takes a
copy of that voice after its insert. Listen to its tail under the next kick.

```neume
@bpm 120
voice pulse with kit :default = "bd ~ ~ ~"
voice answer with kit :default = "~ sd ~ hh"
fx answer : delay time_l_s=0.375 time_r_s=0.5 feedback=0.35 mix=0.3
send room : reverb decay_s=1.8 mix=1
send answer -> room amount=-14
```

Raise `amount` toward `-6` to hear more of the room. The return's `mix=1`
adds only reflections to the dry path. Try `mix=1` on the delay insert to
hear the answering hits solely as echoes. To share the room, add
`send pulse -> room amount=-20`. You can put `reverb` on an insert or
use `delay` on a return with the same parameter names. Inside a bus
pipeline call, use `wet=0.3` for the mix parameter.

#### Change the mix during playback

Once the score starts, **Live mix** appears below Transport. Drag the
delay feedback slider to 70% and let the echoes build. Pull the room
send down to **Off**. The room decays while the delay keeps repeating.
Use the arrow keys to make small adjustments. **Reset** restores the
playing score's values.

Each delay insert has its own feedback control, including delays inherited
from a bus. A delay return has one feedback control shared by all its
sources. Each route into any return gets its own send level in dB.
A pre-fader send taps the signal after inserts and before the fader.
A post-fader send follows the fader and pan. Both work on voices and
submix groups.

The controls follow the sounding revision. You can keep mixing it while
another revision waits for its launch. The new revision starts with its
own settings. To save a change, write the value into the score. For
example, 70% feedback is `feedback=0.7` and a −6 dB send is `amount=-6`.

Live mixing uses AudioWorklet on HTTPS or localhost. The worker prepares
up to 128 MiB of stereo voice audio and the worklet processes the effects
continuously across repeats. Browsers without AudioWorklet play a fixed
stereo mix. Use the native runtime for automation and external plug-ins.
[Worked score](https://github.com/neume-lang/neume/blob/main/examples/workbench/echoes-and-room.neu) ·
[DSP effects](./dsp-effects.md)

#### Map one knob to a performance macro

Choose **Help → Open MIDI example** and press **Play**. The example
adds a macro to the two voices above. Start with the **depth · space**
slider at the top of **Live mix**. Move it slowly from left to right.
At the left, the answering hits fill the room. Halfway across, listen
for the stereo repeats. In the last quarter of the turn the feedback
holds steady and the room disappears.

```neume
spread(gesture: <space>, cc: Integer) = {tail=if cc > 96 then 96 else cc, room_level=127 - cc}
macro depth using spread
input knobs : midi ''
route knobs -> macro depth where
    cc 21 -> :space
    tail -> answer.'feedback'
    room_level -> answer.'send.room'
```

The gesture supplies one integer from 0 to 127. The two fields of the
record give the knob two different curves. `tail` stops at 96, about
73% feedback. `room_level` runs in reverse. Change 96 in both places
to 64 to hear the delay settle earlier in the turn.

1. Click **MIDI** in **Live mix**. Allow MIDI input and select your
   controller. The Workbench selects a lone input for you.
2. Turn CC 21. If you prefer another knob, click **Learn** under
   **depth · space** and turn it. Watch both levels move and the bar
   count continue. **Learn** under a level controls just that level.
3. Press **Clear** to remove a learned assignment and return to any
   binding written in the score. **Reset** restores the playing values
   and the first macro state. It keeps the assignments.
4. When you're done, press **Stop** and **Restore previous draft**.
   Restore the draft before reloading the page.

The example's empty port string accepts the selected input. To identify
a device in the score, use part of its name, as in
`input knobs : midi 'Launch' channel 2`. Learn remembers the port,
channel and CC in this page and overrides the corresponding score
binding. It survives a new launch with the same named control. To
keep a mapping after a reload, put it in the score.

#### Choose a mixer destination

For a single send, replace the macro route with
`route knobs cc 21 -> answer.'send.room'`. Press Tab after the arrow
to see destinations declared in the draft. You can also add a
[checked CC mapping](../how-to/route-midi-in.md#shape-a-controller-range)
with `using`.

| Workbench destination | What moves |
| --- | --- |
| `answer.'feedback'` | The voice's delay feedback, from 0 to 97%. |
| `answer.'feedback.2'` | Delay in the second insert slot, counting inherited bus inserts first. |
| `echoes.'feedback'` | Feedback shared by all sources of the delay return named `echoes`. |
| `answer.'send.room'` | One voice or submix's send to any named return. CC 0 is Off, 64 is about −6 dB and 127 is 0 dB. |
| `answer.'send.room.2'` | The second send between this source and return in declaration order. |

Number the slots or sends when a short name could mean two controls.
To sample a knob at each bar start, write
`cc 21 -> :space on downbeat`. The worklet uses the last value it
received. This follows the playing score's bar even with **Launch**
set to **8 bars**. Gestures in a stateful macro share the state of
that route. A new revision starts in its own initial state.

The Workbench listens to absolute seven-bit CC messages on one selected
Web MIDI input. It requests access when you click **MIDI**. Click again
to disconnect. If the browser lacks Web MIDI, play the same gestures
with the on-screen sliders. Use the native session for scene banks,
note input, CV and plug-in parameters.

## Check the standard scores

The portable score fixture uses the standard package assembly in native
Rust and WebAssembly. Both builds check the realized roles in *Cycle Flower*,
the 22-shruti tuning and three voices of *Yaman in Teental*, and the combined
effect of the two knobs in *Yaman response study*. CI compares the ordered
note events across the two builds, including onset, duration, velocity,
and channel. These checks run before any renderer opens an audio device.
[Cycle Flower](../tutorials/16-cyclic-interlocking/index.md) ·
[Yaman in Teental](https://github.com/neume-lang/neume/blob/main/examples/book/hindustani/04-yaman-in-teental.neu) ·
[Yaman response study](https://github.com/neume-lang/neume/blob/main/examples/small/performance/yaman_lens_response.neu)

The package completion query uses the active imports and the typed context
at the cursor. The TUI and language server use that query, which is also
available to portable editors.
Each suggestion carries its parameters and names the sorts an explicit
bridge would need to connect. The editor chooses how to present and
insert it.
[Completion protocol](https://github.com/neume-lang/neume/blob/main/crates/neume-app/src/completion.rs)

## Render a schedule

The Chromium fixture validates *prepared render batches* before passing
events to the audio callback. It compares the stereo output from the
AudioWorklet with a second instance of the same WebAssembly renderer,
including silence up to the first scheduled note. The fixture exercises
subtractive, FM, wavetable, sample, tonal drum, and General MIDI drum
paths. It uses an offline audio context. Measure live callback deadlines
on the browser and device you intend to use.
[AudioWorklet example](https://github.com/neume-lang/neume/tree/main/examples/audio-worklet) ·
[Render batch contract](../explanation/scheduling-and-rt-safety.md#browser-render-batches)

## Store a project revision

The storage fixture records a manifest that names the score and its
assets by digest. Once the data is present, an atomic manifest update
makes the revision visible to the reader. The fixture exercises the
Origin Private File System (OPFS) and a chunked IndexedDB fallback. In
Chromium it checks stale writers, interrupted writes, corrupted assets,
and reload from a previous valid revision.
[Storage example](https://github.com/neume-lang/neume/tree/main/examples/browser-storage) ·
[Repository format](https://github.com/neume-lang/neume/blob/main/docs/architecture/browser-storage.md)

## Applications

Author and perform scores with the native CLI or TUI. The browser runtime
and its fixtures are interfaces for developers building a browser host.
Use the portable compiler to prepare typed scores, run lens and
handler law checks, and build macro tables. Attach a compatible provider
in the application if a score reads external calibration data. The
AudioWorklet fixture renders prepared events. The Workbench runs
MIDI CC routes to its live mixer. CV and hosted plug-in routes run
in the native session.
[Checked effects across hosts](integration-contracts.md#checked-effects-across-hosts) ·
[Runtime providers](integration-contracts.md#runtime-providers)
[Feature availability](roadmap-boundaries.md) ·
[Portable semantic boundary](../explanation/architecture.md#portable-semantic-boundary)
