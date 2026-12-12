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

The preview renders a bounded stereo loop in the compiler worker using
Neume's built-in instruments. It reads the score's tuning and tempo
points, then loops the rendered samples in Web Audio. The current preview
supports note patterns with built-in synths. For a score with sends,
arrangement, hardware routes, or live controls, the compiler can still
check the source and the transport explains which playback feature it
needs.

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

In the same editor, start typing `fx pulse : delay fee` to complete
`feedback` with its default. Use a return to add some room around the
echoes.

```neume
voice pulse with kit :default = "bd ~ hh sd"
fx pulse : delay feedback=0.4 mix=0.25
send room : reverb decay_s=2.2 mix=1
send pulse -> room amount=-18
```

Press **Check** to validate the score in the browser. Play the inserts and
send return with the native runtime.

## Check a build

The browser fixture verifies the walkthrough, package suggestions, launch
timing, playback through an invalid draft, and an offline reload. It reports the frames from
the same synthesizer at 44.1 kHz. It uses a disposable browser profile and
mutes the device output.

```sh
cargo test --locked -p neume-web
node examples/workbench/run.mjs /path/to/chromium /tmp/neume-workbench
```

The first stripped WebAssembly build measured 10.10 MB on disk, 2.62 MB
with gzip, and 1.70 MB with Brotli. These figures describe the compiler and
preview synth module. The editor shell and worked score are separate
resources.
