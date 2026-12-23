# The first browser loop

Open the workbench and press **Play**. The first line of notes asks a
question. The second answers after two rests. The pitches use degrees and the
score declares its tuning near the top. Edit the last degree of the answer
and press **Play** again while the loop is running. You can also use
Ctrl/Command+Enter. The new answer waits for the next bar, as indicated
in the Transport pane. Choose **4 bars** to let the one-bar loop repeat
under a longer phrase. Watch the current bar and beat, and read the
launch point and seconds left under the queued revision. Try **1/2 beat**
for a quick pickup or **1/3 beat** for a triplet entrance. **Immediate**
plays an edit as soon as its audio is ready.

Delete the closing quote from the answer and check again. Read the diagnostic
and listen for the same loop. **Go to error** takes you back to the place the
compiler marked. Restore the quote and play the corrected draft.
Press **Stop** or Escape to stop the loop. The app saves the draft, including
unfinished edits, in this browser. Download a `.neu` copy to take it to
another machine. **Open .neu** reads a score from your device. Use **Restore
previous draft** to return to the text you had open. [First loop](first-loop.neu)

## Run locally

Install the pinned Rust toolchain, its `wasm32-unknown-unknown` target,
a Clang and LLVM archiver with WebAssembly support, and Python 3. From the
repository root, run:

```sh
rustup target add wasm32-unknown-unknown
CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar \
  bash scripts/build-workbench.sh /tmp/neume-workbench
python3 -m http.server --bind 127.0.0.1 --directory /tmp/neume-workbench 8080
```

Open [the local workbench](http://127.0.0.1:8080/). The app loads the compiler
when you ask for a check, playback, or completions. The service worker caches
the compiled application for offline reloads on this origin.

## Playback in this preview

The worker renders the built-in instruments at the score's tuning and
tempo. When a score has a delay or a send, the browser mixes individual
voices as they play. Live mixing requires AudioWorklet on localhost or
HTTPS. The stereo preview runs on browsers without AudioWorklet.
Use the native runtime for arrangements, note input, CV and automation.

Type `with synth :so` on a voice declaration to see the matching presets
near the cursor. Move through the menu with the arrow keys to read what
each choice does, and press Tab to insert the selected name. After a pipe,
the menu suggests transforms. On a `use` line, it shows packages. **Complete**
opens the same menu on demand.

On a new line, type `voice drums with kit :` and press **Tab** to see the
built-in drum kit. Press **Tab** again to insert `default`, then add
`= "bd hh sd hh"`. Play the loop to hear the kick and snare mark the
pulse under the two phrases.

To choose a different kick and snare for that groove, declare a kit and
route the voice to it:

```neume
percussion hybrid = kit { bd: :kick808_bus, sd: :snare909_bus }
voice drums on hybrid = "bd hh sd hh"
```

Inside the braces, type a stroke name or press **Tab** to see the list.
After `bd: :`, press **Tab** to browse individual drum presets. Play the
same pattern and listen for the changed kick and snare. The hi-hat keeps
its sound.

Type `@scale :` or `@tuning :` and press **Tab** to browse the catalog. Type
part of a name, such as `@scale :ya`, to narrow it down. Use the arrows to
move through the list and press **Tab** again to insert the selection.

Click **Shortcuts** or press Alt+Shift+/ to open the key guide from the score.
Press **Help** to reopen the walkthrough.

After `@cycle :`, try `carnatic_adi` to see the grouping of its pulse cycle.
Inside a pattern, type `^` for relative degrees or use Tab on an empty
step to browse rests, subdivisions, and holes. Type `module Contour ex`
on a new line to see the two continuations allowed by the grammar.

## Try argument and effect completion

For a worked argument completion, put the cursor inside
`color()` after a voice's pipe and press Tab. Accept **Pitch list and
chance**, then try changing the probability. Put the cursor inside the
pitch list to browse MIDI keys or type a prefix to narrow the results.

## Hear echoes and room reflections

Open [Echoes and room](echoes-and-room.neu) with **Open .neu** and press
**Play**. The answering hits echo in stereo and feed the room return.
The kick keeps the downbeat clear.

While the loop plays, drag **Delay 1 feedback** from 35% toward 70%.
Each echo feeds more of itself back through the delay. Drag
**answer → room** down to **Off**. Listen for the room to die away
while the echoes continue. Raise the send to −6 dB to bring them back
into the room. **Reset** returns both sliders to the playing score.

Add `send pulse -> room amount=-20` and press **Play**. At the next
launch a second send slider appears. Move it to put the kick in the room
independently of the answering voice. Use the arrow keys for small
adjustments. To keep a setting for future launches, edit `feedback` or
`amount` in the score.

## Put both controls on a knob

Choose **Help → Open MIDI example** to load the same score and press
**Play**. Drag **depth · space** to raise feedback while pulling the room
send down. The gesture is a performance macro. The score caps one lane
at 96 and reverses the other.

Click **MIDI**, allow access and select an input. Use CC 21 or click
**Learn** below **depth · space** and turn your preferred knob. To give
the send a separate knob, click **Learn** under **answer → room**.
**Clear** removes a learned binding. Write your CC into the route to
keep it after a reload. **Restore previous draft** brings back your
earlier score while the page is open.

Try adding `on downbeat` after `:space` in the route and press **Play**.
Once that revision starts, turn the knob several times during a bar.
The last value sets both levels on the next downbeat.
[Workbench MIDI destinations](https://neumelang.org/book/reference/browser-runtime.html#choose-a-mixer-destination)

## Check a build

The browser fixture verifies the walkthrough, package suggestions, launch
timing, playback through an invalid draft, and an offline reload. It checks
the effects at 44.1 kHz and moves the live controls during playback.
It simulates two MIDI inputs, checks permission refusal, Learn, filtering,
reconnection and launch handoff, and measures a macro's effect on the
rendered waveform. It uses a disposable browser profile with muted output.

```sh
cargo test --locked -p neume-web
node examples/workbench/run.mjs /path/to/chromium /tmp/neume-workbench
```

The first stripped WebAssembly build measured 10.10 MB on disk, 2.62 MB
with gzip, and 1.70 MB with Brotli. These figures describe the compiler and
preview synth module. The editor shell and worked score are separate
resources.
