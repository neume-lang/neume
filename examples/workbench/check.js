import { barAtTime, formatPosition, nextLaunch } from "/workbench/launch.js";

const frame = document.getElementById("workbench");

function expect(condition, detail) {
  if (!condition) throw new Error(detail);
}

async function until(condition, failure) {
  for (let tries = 0; tries < 180; tries += 1) {
    if (condition()) return;
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  throw new Error(failure());
}

function read() {
  const document = frame.contentDocument;
  return id => document?.getElementById(id);
}

function verifyLaunchGrid() {
  const loop = {
    at: 2, bar: 0, frames: 108000, sample_rate: 48000,
    grid: { beat_ticks: 240, bar_ticks: 720, end_tick: 1440, tempo: [
      { tick: 0, frame: 0, frames_per_tick: 50 },
      { tick: 720, frame: 36000, frames_per_tick: 100 },
    ] },
  };
  expect(nextLaunch(loop, "bar", 2.1).at === 2.75, "the first bar uses the original tempo");
  expect(nextLaunch(loop, "half-bar", 2.81).at === 3.5, "the half-bar follows the tempo change");
  expect(nextLaunch(loop, "beat", 2.81).at === 3.25, "each beat follows the odd meter and new tempo");
  expect(nextLaunch(loop, "beat", 4.15).at === 4.25, "a late edit can launch on the loop wrap");
  expect(nextLaunch(loop, "beat", 4.28).at === 4.5, "the beat grid repeats with the PCM loop");
  expect(nextLaunch(loop, "beat", 2.24).at === 2.5, "a beat too close to schedule advances to the next one");
  expect(nextLaunch(loop, "1/2-beat", 2.3).at === 2.375, "half-beats divide the active meter's beat");
  expect(nextLaunch(loop, "1/3-beat", 2.8).at === 2 + 44000 / 48000, "triplets follow the tempo change");
  expect(nextLaunch(loop, "1/4-beat", 2.1).at === 2.125, "the beat can be split into quarters");
  expect(nextLaunch(loop, "1/6-beat", 2.05).at === 2 + 4000 / 48000, "the beat can be split into sextuplets");
  expect(nextLaunch(loop, "1/8-beat", 2.01).at === 2.03125, "the beat can be split into eighths");
  const positionAt = time => formatPosition(loop.grid, barAtTime(loop, time));
  expect(positionAt(2.25) === "Bar 1 · beat 2", "the playhead follows the meter's beat unit");
  expect(positionAt(3.25) === "Bar 2 · beat 2", "the playhead follows the new tempo");
  expect(positionAt(4.5) === "Bar 3 · beat 2", "the bar counter advances across loop repeats");
  const triplet = nextLaunch(loop, "1/3-beat", 2.8);
  expect(formatPosition(loop.grid, triplet.bar, "1/3-beat") === "Bar 2 · beat 1 + 1/3",
    "the launch readout keeps the exact triplet position");
  const halfBar = nextLaunch(loop, "half-bar", 2.1);
  expect(formatPosition(loop.grid, halfBar.bar, "half-bar") === "Bar 1 · beat 2 + 1/2",
    "the half-bar in an odd meter is displayed within the beat");

  const oneBar = { ...loop, frames: 36000, grid: { ...loop.grid, end_tick: 720, tempo: loop.grid.tempo.slice(0, 1) } };
  for (const bars of [2, 4, 8]) {
    const launch = nextLaunch(oneBar, `${bars}-bars`, 2.1);
    expect(launch.at === 2 + 0.75 * bars && launch.bar === bars, `${bars} bars count across one-bar repeats`);
  }
  expect(nextLaunch(oneBar, "4-bars", 5.1).at === 8, "the four-bar grid continues after its first boundary");
  const threeBars = { ...loop, frames: 180000, grid: { ...loop.grid, end_tick: 2160 } };
  expect(nextLaunch(threeBars, "4-bars", 2.1).at === 6.5, "a four-bar boundary can fall inside a later repeat");

  const onBeat = { ...oneBar, ...nextLaunch(oneBar, "beat", 2.1) };
  expect(nextLaunch(onBeat, "2-bars", 2.3).at === 3.5, "a beat launch preserves the longer grid's phase");
  const immediate = { ...oneBar, ...nextLaunch(oneBar, "immediate", 2.375) };
  expect(immediate.at === 2.375, "Immediate bypasses the grid");
  expect(nextLaunch(immediate, "bar", 2.4).at === 2.75, "an immediate launch preserves the running downbeat");
  expect(nextLaunch(null, "8-bars", 2).at === 2, "a stopped transport starts without waiting");
}

async function verifyWorker() {
  const worker = new Worker("/workbench/compiler.js", { type: "module" });
  const firstLoop = await (await fetch("/workbench/first-loop.neu")).text();
  const source = `${firstLoop}\nvoice drums with kit :default = "bd hh sd hh"\n`;
  async function exchange(command) {
    worker.postMessage({ id: 1, command });
    const reply = await new Promise(resolve => {
      worker.onmessage = ({ data }) => resolve(data.result);
    });
    expect(reply.status !== "error", reply.message);
    return reply;
  }
  try {
    const result = await exchange({
      operation: "compile",
      command: { operation: "open", label: "first-loop.neu", source },
    });
    expect(result.status === "compiled", result.message ?? "example compiles");
    expect(result.voices === 3, "the drum kit compiles alongside both melodic voices");
    const audio = await exchange({ operation: "render", sample_rate: 44100 });
    expect(audio.status === "rendered", "worker rendered a stereo loop");
    expect(audio.samples.length === 2 * audio.frames, "PCM length matches the render report");
    expect(audio.samples.every(Number.isFinite), "PCM samples are finite");
    expect(audio.samples.some(sample => Math.abs(sample) > 0.00001), "PCM includes audible samples");
    const configured = source.replace('voice drums with kit :default',
      'percussion hybrid = kit { bd: :kick808_bus, sd: :snare909_bus }\nvoice drums on hybrid');
    const updated = await exchange({
      operation: "compile",
      command: { operation: "replace", expected_document_revision: 1, source: configured },
    });
    expect(updated.status === "compiled" && updated.voices === 3, "a customized kit remains one voice");
    const remapped = await exchange({ operation: "render", sample_rate: 44100 });
    expect(remapped.status === "rendered" && remapped.frames === audio.frames, "the kit keeps the authored loop length");
    expect(remapped.samples.some((sample, index) => Math.abs(sample - audio.samples[index]) > 0.01),
      "the workbench renders the configured drum sounds");
    const echoSource = '@bpm 120\nvoice hits with kit :default = "hh ~ ~ ~"\n'
      + 'fx hits : delay time_l_s=0.375 time_r_s=0.5 feedback=0 mix=0.5\n';
    const echoRevision = await exchange({
      operation: "compile",
      command: { operation: "replace", expected_document_revision: 2, source: echoSource },
    });
    expect(echoRevision.status === "compiled", echoRevision.message);
    const echo = await exchange({ operation: "render", sample_rate: 44100 });
    const wetSource = echoSource + 'send room : reverb decay_s=1.8 mix=1\nsend hits -> room amount=-6\n' + `
input knobs : midi ''
sweep(g: <echo, clear>, cc: Integer) = {tail=cc, space=if cc > 0 then 64 else 0}
macro depth using sweep
route knobs -> macro depth where
    cc 20 -> :echo
    cc 21 -> :clear on downbeat
    tail -> hits.'feedback'
    space -> hits.'send.room'
`;
    const wetRevision = await exchange({
      operation: "compile",
      command: { operation: "replace", expected_document_revision: 3, source: wetSource },
    });
    expect(wetRevision.status === "compiled", wetRevision.message);
    const wet = await exchange({ operation: "render", sample_rate: 44100 });
    expect(wet.status === "rendered" && wet.frames === echo.frames, "effect processing preserves the loop length");
    const peak = (start, end, measure) => {
      let value = 0;
      for (let frame = Math.round(start * 44100); frame < end * 44100; frame += 1) {
        value = Math.max(value, Math.abs(measure(frame * 2)));
      }
      return value;
    };
    expect(peak(0.379, 0.417, index => echo.samples[index]) > 0.001, "a delay insert makes an audible left echo");
    expect(peak(0.504, 0.545, index => echo.samples[index + 1]) > 0.001, "a delay insert makes an audible right echo");
    expect(peak(0.2, 0.32, index => wet.samples[index] - echo.samples[index]) > 0.00001,
      "the reverb return rings during the rest before the first echo");
    const live = await exchange({ operation: "render", sample_rate: 44100, live: true });
    expect(live.mix.controls.length === 2, "the insert and send expose separate controls");
    await verifyLiveMix(live);
    return audio.frames;
  } finally {
    worker.terminate();
  }
}

async function verifyLiveMix(pcm) {
  const context = new OfflineAudioContext(2, pcm.frames * 2, pcm.sample_rate);
  await context.audioWorklet.addModule("/workbench/mixer.js");
  const mixer = new AudioWorkletNode(context, "neume-live-mix", {
    outputChannelCount: [2],
    processorOptions: {
      module: pcm.module, plan: new TextEncoder().encode(JSON.stringify(pcm.mix)),
      frames: pcm.frames, stems: 1,
    },
  });
  const gate = context.createConstantSource();
  gate.connect(mixer).connect(context.destination);
  gate.start();
  gate.stop(context.length / context.sampleRate);
  const ready = new Promise((resolve, reject) => {
    mixer.port.onmessage = ({ data }) => { if (data === "ready") resolve(); };
    mixer.onprocessorerror = () => reject(new Error("live worklet failed"));
  });
  mixer.port.postMessage({ samples: pcm.samples }, [pcm.samples.buffer]);
  await ready;
  mixer.port.postMessage({ clock: { at: 0, bar: 0, frames: pcm.frames, sample_rate: pcm.sample_rate,
    grid: pcm.grid, outputs: pcm.mix.midi.routes.map(r => r.outputs) } });
  const receipts = [];
  mixer.port.onmessage = ({ data }) => receipts.push(data);
  const suspend = context.suspend(0.15);
  const render = context.startRendering();
  await suspend;
  // Change feedback while the first hit is in the delay line. Cut the
  // reverb feed after the first loop so its existing tail can decay.
  mixer.port.postMessage({ moves: [{ route: 0, gesture: 0, cc: 111 }] });
  const release = context.suspend(0.8);
  await context.resume();
  await release;
  mixer.port.postMessage({ index: 0, value: 0 });
  const second = context.suspend(1.9);
  await context.resume();
  await second;
  mixer.port.postMessage({ moves: [127, 0].map(cc => ({ route: 0, gesture: 1, id: 1, downbeat: true, cc })) });
  await context.resume();
  const output = (await render).getChannelData(0);
  await until(() => receipts.length >= 2, () => "the downbeat move didn't run");
  expect(receipts.length === 2 && receipts[0].levels[1] > 0.8 && receipts[1].levels[0] === -90,
    "the next downbeat samples only the final knob position " + JSON.stringify(receipts));
  function peak(start, end) {
    return output.subarray(Math.round(start * 44100), Math.round(end * 44100))
      .reduce((max, sample) => Math.max(max, Math.abs(sample)), 0);
  }
  expect(peak(0.752, 0.79) > 0.001, "the feedback move produces another echo");
  expect(peak(2.002, 2.04) > 0.001, "turning down the send keeps the next dry attack");
  expect(peak(0.24, 0.32) > peak(2.24, 2.32), "the next reverb tail is quieter after cutting the send");
}

async function test() {
  await until(() => read()("score")?.value.includes("@tuning"), () => "default score failed to load");
  let get = read();
  expect(get("guide").open, "the walkthrough opens on the first visit");
  get("skip-guide").checked = true;
  get("guide").close();
  get("help").click();
  expect(get("guide").open, "Help reopens the walkthrough");
  get("guide").close();

  const original = get("score").value;
  const localDraft = '# Opened from disk\nvoice test with synth :soft_lead = "^1"\n';
  const files = new DataTransfer();
  files.items.add(new File([localDraft], "new-score.neu", { type: "text/plain" }));
  get("open-file").files = files.files;
  get("open-file").dispatchEvent(new Event("change"));
  await until(() => get("score").value === localDraft, () => "the local score did not open");
  get("restore-draft").click();
  expect(get("score").value === original, "the previous draft can be restored after opening a score");

  get("shortcuts").click();
  expect(get("shortcut-menu").open, "the Shortcuts button opens the key guide");
  get("shortcut-menu").close();
  get("score").focus();
  get("score").dispatchEvent(new KeyboardEvent("keydown", {
    code: "Slash", key: "?", altKey: true, shiftKey: true, bubbles: true,
  }));
  expect(get("shortcut-menu").open, "the keyboard opens the same key guide from the editor");
  get("shortcut-menu").close();

  const score = get("score");
  function typeSource(text) {
    score.value = text;
    score.focus();
    score.setSelectionRange(text.length, text.length);
    score.dispatchEvent(new Event("input", { bubbles: true }));
  }
  function press(key) {
    score.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  }
  function typeAt(marked) {
    const cursor = marked.indexOf("¦");
    typeSource(marked.replace("¦", ""));
    score.setSelectionRange(cursor, cursor);
  }
  function offers(text) {
    return !get("inline-completions").hidden && !get("completion-options").hidden
      && Array.from(get("completion-options").querySelectorAll("li span")).some(item => item.textContent === text);
  }
  typeSource('voice drums with kit :');
  press("Tab");
  await until(() => !get("inline-completions").hidden, () => "Tab should open the drum kit catalog");
  expect(get("completion-options").children.length === 1, "the kit catalog contains only the built-in kit");
  expect(get("completion-options").querySelector("span").textContent === "default", "the default kit is suggested");
  expect(get("completion-detail").textContent.includes("General MIDI"), "the kit has an explanation");
  press("Tab");
  expect(score.value === "voice drums with kit :default", "Tab inserts the drum kit after the colon");
  typeSource("percussion pulse = kit 'de");
  await until(() => !get("inline-completions").hidden, () => "typing a kit prefix should show the kit");
  press("Tab");
  expect(score.value === "percussion pulse = kit 'default'", "a kit name can also be quoted");

  typeSource("percussion hybrid = kit { b");
  await until(() => get("completion-options").textContent.includes("bd") && !get("inline-completions").hidden,
    () => "a configured kit should suggest drum strokes");
  typeSource("percussion hybrid = kit { bd: :kick8");
  await until(() => get("completion-options").textContent.includes("kick808_bus") && !get("inline-completions").hidden,
    () => "a kit assignment should suggest the matching individual drum sound");
  press("Tab");
  expect(score.value.endsWith("bd: :kick808_bus"), "Tab inserts the preset inside the kit");
  typeSource("percussion hybrid = kit { bd: ");
  press("Tab");
  await until(() => !get("inline-completions").hidden, () => "Tab should open the individual drum sound catalog");
  expect(Array.from(get("completion-options").querySelectorAll("small")).every(kind => kind.textContent === "Drum sound"),
    "the kit catalog excludes melodic presets");

  typeSource("@scale :");
  press("Tab");
  await until(() => !get("inline-completions").hidden, () => "Tab should open the scale catalog");
  expect(get("completion-options").children.length > 20, "the complete scale catalog is available");
  expect(get("completion-options").textContent.includes("yaman"), "the catalog contains modal frames from the compiler");
  typeSource("@tuning :");
  press("Tab");
  await until(() => get("completion-options").textContent.includes("sruti_22") && !get("inline-completions").hidden,
    () => "Tab should open the tuning catalog");
  typeSource("@scale :dor");
  await until(() => get("completion-options").textContent.includes("dorian") && !get("inline-completions").hidden,
    () => "scale suggestions should filter while typing");
  press("Tab");
  expect(score.value === "@scale :dorian", "a selected scale inserts valid directive syntax");
  typeSource("@tuning :24");
  await until(() => get("completion-options").textContent.includes("24edo") && !get("inline-completions").hidden,
    () => "digit-prefixed tuning names should match");
  press("Tab");
  expect(score.value === "@tuning '24edo'", "digit-prefixed tuning names are inserted as valid strings");
  typeSource("@cycle :carnatic_a");
  await until(() => get("completion-options").textContent.includes("carnatic_adi") && !get("inline-completions").hidden,
    () => "cycle completion should resolve the rhythm catalog");
  expect(get("completion-detail").textContent.includes("4+2+2"), "a cycle explains how its pulses are grouped");
  typeSource("module Colors ex");
  await until(() => get("completion-options").textContent.includes("extends") && !get("inline-completions").hidden,
    () => "module keyword completion comes from the actual grammar");
  expect(Array.from(get("completion-options").querySelectorAll("li span")).every(item => item.textContent.startsWith("ex")),
    "grammar continuations match the replacement prefix");
  typeSource("module Colors ");
  press("Tab");
  await until(() => get("completion-options").textContent.includes("where") && !get("inline-completions").hidden,
    () => "Tab browses the grammar when the cursor has no prefix");
  expect(!get("completion-options").textContent.includes("@scale"), "a module header shows its continuations");
  typeSource("phrase: Pat");
  await until(() => get("completion-options").textContent.includes("Pattern") && !get("inline-completions").hidden,
    () => "a type annotation should suggest types");
  typeSource('voice lead with synth :pluck = "^');
  await until(() => get("completion-options").textContent.includes("^1") && !get("inline-completions").hidden,
    () => "pattern mini-notation should suggest relative degrees");
  typeSource("effect dial.read(): Integer\nanswer = perform dial.re");
  await until(() => get("completion-options").textContent.includes("dial.read") && !get("inline-completions").hidden,
    () => "perform should suggest checked effect operations from the score");
  expect(get("completion-detail").textContent.includes("Integer"), "operation help shows its result type");
  press("Tab");
  expect(score.value.endsWith("perform dial.read()"), "inserting a request places the cursor within its arguments");
  expect(score.selectionStart === score.value.length - 1, "caret is ready for operation arguments");
  typeSource('voice answer with synth :pluck = "~" |> transp');
  await until(() => get("completion-options").textContent.includes("transpose") && !get("inline-completions").hidden,
    () => "a pattern pipe should suggest the registered transforms");
  expect(get("completion-detail").textContent.includes("semitones"), "the transform has an explanation");
  const argumentVoice = 'voice mixed with synth :pluck = "60 [64 67] ~ 56" |> ';
  typeAt(`${argumentVoice}color(¦)`);
  press("Tab");
  await until(() => offers("Pitch list and chance"), () => "color should offer a usable call without unrelated operations");
  expect(!offers("index") && get("completion-detail").textContent.includes("Editing notes"), "the first slot describes the list of MIDI keys");
  press("Tab");
  expect(score.value.endsWith("color([60, 64, 67], 0.25)"), "Tab fills both required color arguments");
  typeAt(`${argumentVoice}color([60, 6¦9], 0.25)`);
  await until(() => offers("64"), () => "a list element gets MIDI keys even in the middle of a token");
  press("ArrowDown");
  press("Tab");
  expect(score.value.endsWith("color([60, 64], 0.25)"), "completion replaces the whole number and keeps both closing delimiters");
  typeAt(`${argumentVoice}color([60], 0.¦)`);
  await until(() => offers("0.25"), () => "the second argument suggests probabilities while typing");
  expect(get("completion-detail").textContent.includes("Editing chance"), "the details track the active argument");
  typeSource(`${argumentVoice}compose(color([60], 0.25), trans`);
  await until(() => offers("transpose"), () => "an unfinished transform argument gets transform names");
  typeAt(`${argumentVoice}transpose(-¦)`);
  await until(() => offers("-12"), () => "the signed integer menu updates inside transpose");
  press("Tab");
  expect(score.value.endsWith("transpose(-12)"), "Tab replaces the partial negative number");
  typeAt(`${argumentVoice}noise(:pi¦)`);
  await until(() => offers(":pitch"), () => "enum arguments suggest accepted symbols");
  press("Tab");
  expect(score.value.endsWith("noise(:pitch)"), "symbol completion keeps one colon");
  typeAt(`${argumentVoice}color([60], 0.25, se¦)`);
  await until(() => offers("seed"), () => "the recognized named argument is suggested");
  press("Tab");
  expect(score.value.endsWith("seed = )"), "choosing a named argument leaves room for the value");
  await until(() => offers("0"), () => "the editor opens value hints at the new argument");
  typeAt(`${argumentVoice}transpose(13¦)`);
  press("Tab");
  await until(() => !get("inline-completions").hidden && get("completion-options").hidden,
    () => "custom values with no canned matches still show the call's signature");
  expect(get("completion-detail").textContent.includes("Editing pitch_steps"), "a hint-only menu identifies the current argument");

  typeSource("fx mixed : dela");
  await until(() => offers("delay"), () => "an insert suggests the audio effect name");
  press("Tab");
  expect(score.value === "fx mixed : delay", "a track effect is inserted without parentheses");
  typeSource("fx mixed : delay fee");
  await until(() => offers("feedback"), () => "delay suggests its DSP parameter names");
  press("Tab");
  expect(score.value === "fx mixed : delay feedback = 0.4", "the parameter example uses the DSP default");
  typeSource("send space : reverb decay=");
  await until(() => offers("1.8"), () => "reverb accepts the decay alias and suggests values");
  expect(get("completion-detail").textContent.includes("seconds"), "DSP value help includes units");
  typeAt("instrument lead = synth :pluck\nbus wet = lead |> delay(¦)");
  press("Tab");
  await until(() => offers("feedback"), () => "a bus pipeline uses the audio-delay parameters");
  expect(!offers(":beats") && get("completion-detail").textContent.includes("Repeat the audio"),
    "the bus insert has audio-specific help");
  typeAt(`${argumentVoice}delay(1, :be¦)`);
  await until(() => offers(":beats"), () => "a voice pipeline uses the pattern-delay units");
  expect(!offers("feedback"), "the pattern delay menu omits audio-specific fields");
  typeSource("use org.neume.structure.cyclic_interlocking exposing [point");
  await until(() => get("completion-options").textContent.includes("pointed_cycle") && !get("inline-completions").hidden,
    () => "the exposing list should suggest public members from the selected package");
  typeSource("# voice alto with synth :so");
  press("Tab");
  expect(get("inline-completions").hidden, "comments have no source completions");

  const incomplete = `${original}\nvoice accent with synth :s`;
  get("score").value = incomplete;
  get("score").focus();
  get("score").setSelectionRange(incomplete.length, incomplete.length);
  get("score").dispatchEvent(new Event("input", { bubbles: true }));
  await until(() => get("completion-options").textContent.includes("soft_lead"), () => "typing at a synth cursor should suggest presets");
  expect(!get("inline-completions").hidden, "suggestions open at the cursor as the user types");
  expect(Array.from(get("completion-options").querySelectorAll("small")).every(kind => kind.textContent === "Synth preset"), "this cursor only shows playable synth presets");
  expect(get("completion-detail").querySelector("p").textContent.length > 20, "the selected preset has an explanation");
  const first = get("score").getAttribute("aria-activedescendant");
  get("score").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }));
  const selected = get("score").getAttribute("aria-activedescendant");
  expect(selected !== first, "the arrow key moves to another suggestion");
  const inserted = frame.contentDocument.getElementById(selected).querySelector("span").textContent;
  get("score").dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true }));
  expect(get("score").value.endsWith(`:${inserted}`), "Tab replaces the prefix with the selected preset");
  expect(get("inline-completions").hidden, "accepting a suggestion dismisses the menu");
  get("score").value = original;
  get("score").dispatchEvent(new Event("input", { bubbles: true }));

  const frames = await verifyWorker();
  verifyLaunchGrid();
  const starts = [];
  const stops = [];
  const audioNode = frame.contentWindow.AudioBufferSourceNode.prototype;
  const nativeStart = audioNode.start;
  const nativeStop = audioNode.stop;
  audioNode.start = function (at) {
    starts.push({ node: this, at });
    nativeStart.call(this, at);
  };
  audioNode.stop = function (at) {
    stops.push({ node: this, at });
    nativeStop.call(this, at);
  };
  expect(get("launch").value === "bar", "launch quantization defaults to one bar");
  for (const value of ["8-bars", "4-bars", "2-bars", "1/2-beat", "1/3-beat", "1/4-beat", "1/6-beat", "1/8-beat"]) {
    expect(Array.from(get("launch").options).some(option => option.value === value), `the launch menu includes ${value}`);
  }
  const source = `${original.replace("@bpm 100", "@bpm 60")}
voice strikes with kit :default = "hh ~ ~ ~"
fx strikes : delay feedback=0.35 mix=0.3
send room : reverb decay_s=1.8 mix=1
send strikes -> room amount=-14
input knobs : midi 'controller' channel 2
spread(g: <space>, cc: Integer) = {tail=cc, level=127 - cc}
macro depth using spread
route knobs -> macro depth where
    cc 21 -> :space
    tail -> strikes.'feedback'
    level -> strikes.'send.room'
`;
  typeSource(source.replace("strikes.'send.room'\n", "strikes.'send.r"));
  await until(() => offers("strikes.'send.room'"), () => "a macro lane offers the draft's send level");
  press("Tab");
  expect(score.value.endsWith("strikes.'send.room'"), "completing a target closes the quote");
  let requests = 0;
  const port = { name: "Test Controller", id: "a", state: "connected", open: async () => {}, close: async () => {} };
  const other = { ...port, name: "Other", id: "b" };
  const midi = { inputs: new Map([[port.id, port], [other.id, other]]) };
  Object.defineProperty(frame.contentWindow.navigator, "requestMIDIAccess", { value: async options => {
    expect(options.sysex === false, "MIDI access excludes SysEx");
    if (++requests === 1) throw new Error("denied");
    return midi;
  } });
  typeSource(source);
  get("play").click();
  await until(
    () => get("transport").textContent === "Looping revision 1",
    () => `Playback failed. ${get("status").textContent} ${get("diagnostic").textContent}`,
  );
  expect(get("transport-position").textContent === "Bar 1 · beat 1", "the first launch shows the running position");
  const mix = () => Array.from(get("mix-controls").querySelectorAll("input"));
  const [feedback, send] = mix();
  expect(feedback.value === "0.35" && send.value === "-14", "live mix starts at the authored values");
  function slide(input, value) {
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }
  slide(feedback, 0.72);
  slide(send, -90);
  expect(feedback.getAttribute("aria-valuetext") === "72%" && send.getAttribute("aria-valuetext") === "Off",
    "the live readouts follow the controls");
  expect(starts.length === 1 && stops.length === 0 && score.value === source, "a mix change keeps one playing source and the draft");
  get("reset-mix").click();
  expect(feedback.value === "0.35" && send.value === "-14", "reset restores the score while playing");
  const gesture = () => get("mix-gestures").querySelector("input");
  expect(requests === 0 && gesture().max === "127", "playback never asks for MIDI permission");
  slide(gesture(), 127);
  await until(() => send.value === "-90" && feedback.value === "0.97", () => "the screen gesture drives both lanes");
  get("enable-midi").click();
  await until(() => get("midi-status").textContent.includes("Allow MIDI"), () => "MIDI refusal offers recovery");
  get("enable-midi").click();
  await until(() => !get("midi-input").hidden, () => "missing MIDI selector");
  function selectPort(id) {
    get("midi-input").value = id;
    get("midi-input").dispatchEvent(new Event("change"));
  }
  const cc = (device, status, number, value) => device.onmidimessage({ data: Uint8Array.of(status, number, value) });
  selectPort("b");
  cc(other, 0xb1, 21, 0);
  expect(gesture().value === "127", "score port filter ignores other devices");
  selectPort("a");
  expect(!other.onmidimessage, "switching detaches the previous device");
  cc(port, 0xb0, 21, 0);
  expect(gesture().value === "127", "the input channel filters score gestures");
  cc(port, 0xb1, 21, 0);
  await until(() => send.value === "0" && feedback.value === "0", () => "the score CC drives two parameters");
  const learn = el => el.closest(".mix-row").querySelector("button");
  learn(gesture()).click();
  press("Escape");
  expect(learn(gesture()).textContent === "Learn" && !stops.length, "Escape cancels Learn without stopping");
  learn(gesture()).click();
  cc(port, 0x92, 65, 127);
  expect(learn(gesture()).textContent === "Cancel", "notes do not steal Learn");
  cc(port, 0xb2, 65, 127);
  await until(() => send.value === "-90" && feedback.value === "0.97", () => "learn rebinds the macro");
  cc(port, 0xb1, 21, 0);
  expect(gesture().value === "127", "the learned gesture overrides the written binding");
  learn(send).click();
  cc(port, 0xb2, 70, 127);
  await until(() => send.value === "0", () => "learn assigns a single send");
  send.closest(".mix-row").querySelector("button:last-child").click();
  cc(port, 0xb2, 70, 0);
  expect(get("midi-status").textContent.includes("unassigned"), "Clear removes the learned CC");
  port.state = "disconnected";
  midi.onstatechange();
  expect(!port.onmidimessage && !other.onmidimessage, "disconnect never selects another device");
  port.state = "connected";
  midi.onstatechange();
  expect(starts.length === 1 && stops.length === 0 && score.value === source, "MIDI leaves playback and source alone");
  typeSource(`${source}\n# A new revision\n`);
  score.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true }));
  await until(() => !get("queued-launch").hidden, () => "Play while looping should queue the revision");
  expect(get("transport").textContent === "Looping revision 1", "the previous revision keeps playing while the change waits");
  expect(get("launch-revision").textContent.endsWith("· 1 bar"), "the transport identifies the chosen launch boundary");
  expect(get("launch-position").textContent === "Bar 2 · beat 1", "the queued revision names its downbeat");
  expect(starts[1].at === starts[0].at + starts[0].node.buffer.duration,
    "replacement audio is scheduled at the sounding loop's next bar");
  expect(stops[0].at === starts[1].at, "the older buffer stops at the exact new start time");

  cc(port, 0xb2, 65, 64);
  await until(() => send.value === "-6.1", () => "learn survives reconnect and controls only the playing loop");
  slide(send, -7);
  expect(mix()[1] === send && starts.length === 2 && stops.length === 1,
    "changing the sounding send preserves the scheduled handoff");
  const badDraft = `${source}\n# Tāla\nvoice broken on synth = "unclosed\n`;
  get("score").value = badDraft;
  get("score").dispatchEvent(new Event("input"));
  get("check").click();
  await until(() => get("diagnostic").textContent.includes("error[E_PARSE]"), () => "invalid edit should display its diagnostic");
  expect(get("transport").textContent === "Looping revision 1", "invalid edit should retain the playing loop");
  expect(!get("show-error").hidden, "a source diagnostic should expose its location");
  get("show-error").click();
  expect(frame.contentDocument.activeElement === get("score"), "the diagnostic returns focus to the score");
  expect(get("score").selectionStart >= badDraft.indexOf("voice broken"), "the cursor reaches the broken line after Unicode text");
  await until(() => get("transport").textContent === "Looping revision 2", () => "a later Check cannot displace the queued playback");
  expect(mix()[1] !== send && mix()[1].value === "-14", "the new revision takes its own mix settings");
  expect(get("queued-launch").hidden, "the queued notice clears after the audio handoff");
  expect(get("launch-countdown").hidden, "the countdown clears after the audio handoff");
  expect(get("transport-position").textContent.startsWith("Bar 2 ·"), "the live position carries through an edit");
  cc(port, 0xb2, 65, 127);
  await until(() => mix()[1].value === "-90", () => "learned mapping follows the gesture into a new revision");
  get("launch").value = "half-bar";
  get("launch").dispatchEvent(new Event("change"));
  typeSource(`${source}\n# A revision to cancel\n`);
  get("play").click();
  await until(() => get("launch-revision").textContent.endsWith("· half bar"), () => "the boundary selector applies to subsequent launches");
  expect(get("launch-position").textContent === "Bar 2 · beat 3", "the half-bar launch reports its beat");
  expect(starts[2].at === starts[1].at + starts[1].node.buffer.duration / 2,
    "the new setting schedules the half-bar instead of the bar");
  get("launch").value = "immediate";
  typeSource(`${source}\n# Replace the queued change now\n`);
  get("play").click();
  await until(() => get("transport").textContent === "Looping revision 5", () => "Immediate starts the newest revision without waiting for a boundary");
  expect(starts[3].at < starts[2].at, "the immediate submission replaces the launch that was still waiting");
  expect(stops.some(stop => stop.node === starts[2].node && stop.at === undefined), "superseding a launch cancels its future source");
  get("launch").value = "8-bars";
  get("launch").dispatchEvent(new Event("change"));
  typeSource(`${source}\n# Stop before this change starts\n`);
  get("play").click();
  await until(() => get("launch-revision").textContent.endsWith("· 8 bars"), () => "the transport shows the eight-bar grid");
  expect(Math.abs(starts[4].at - starts[0].at - 8 * starts[0].node.buffer.duration) < 1 / 44100,
    "a one-bar score queues eight bars from the transport origin, across earlier launches");
  expect(get("launch-position").textContent === "Bar 9 · beat 1", "the transport shows the exact eight-bar launch position");
  const secondsLeft = () => Number.parseFloat(get("launch-countdown").textContent);
  const initialCountdown = secondsLeft();
  expect(initialCountdown > 0 && Math.abs(initialCountdown - (starts[4].at - starts[4].node.context.currentTime)) < 0.2,
    "the countdown reflects the scheduled Web Audio timestamp");
  const initialPosition = get("transport-position").textContent;
  await until(() => get("transport-position").textContent !== initialPosition && secondsLeft() < initialCountdown,
    () => "the live beat and countdown advance while the launch is queued");
  typeSource(badDraft);
  get("stop").click();
  expect(!port.onmidimessage, "Stop detaches MIDI input");
  expect(get("live-mix").hidden && mix().length === 0, "Stop releases the active mix controls");
  expect(get("transport").textContent === "Stopped", "Stop clears the playing state");
  expect(get("queued-launch").hidden, "Stop clears the queued notice");
  expect(get("transport-position").hidden && get("launch-countdown").hidden, "Stop clears both clocks");
  expect(stops.some(stop => stop.node === starts[4].node && stop.at === undefined), "Stop cancels the future audio source");

  await until(() => get("storage").textContent === "Draft saved", () => get("storage").textContent);
  const registration = await frame.contentWindow.navigator.serviceWorker.ready;
  await until(
    () => frame.contentWindow.navigator.serviceWorker.controller,
    () => "the offline worker did not take control",
  );
  expect(get("workbench-update").hidden, "first startup has no update prompt");
  await fetch("/update-workbench");
  await registration.update();
  await until(
    () => !get("workbench-update").hidden,
    () => "the existing workbench did not announce an available update",
  );
  expect(!frame.contentDocument.body.dataset.fixtureUpdated, "the update waits for an explicit reload");
  const updatedDraft = badDraft + "# Written just before updating\n";
  typeSource(updatedDraft);
  get("workbench-update").click();
  await until(
    () => frame.contentDocument?.body?.dataset.fixtureUpdated === "true" && read()("storage")?.textContent === "Draft restored",
    () => "the workbench did not reload into the newer build",
  );
  expect(read()("score").value === updatedDraft, "the update preserves a draft still waiting to be saved");

  await fetch("/disable-workbench-network");
  const beforeOfflineReload = frame.contentDocument;
  frame.contentWindow.location.reload();
  await until(
    () => frame.contentDocument !== beforeOfflineReload && read()("storage")?.textContent === "Draft restored",
    () => "the draft did not reopen with the network disabled",
  );
  get = read();
  expect(get("score").value === updatedDraft, "offline reload retains exact draft text");
  expect(!get("guide").open, "the walkthrough preference survives the reload");
  expect(get("launch").value === "8-bars", "the launch boundary choice survives the reload");
  get("check").click();
  await until(() => get("diagnostic").textContent.includes("error[E_PARSE]"), () => "the compiler did not restart offline");
  get("help").click();
  get("midi-example").click();
  await until(() => get("score").value.includes("room_level -> answer"), () => "the MIDI example opens offline");
  get("play").click();
  await until(() => !get("live-mix").hidden, () => "the live mixer did not start offline " + get("status").textContent + get("diagnostic").textContent);
  get("stop").click();
  get("restore-draft").click();
  expect(get("score").value === updatedDraft, "opening the MIDI example keeps the previous draft available");
  return { ok: true, framesAt44100: frames, retainedPlayback: true, quantizedLaunch: true, transportReadout: true, offlineDraft: true,
    walkthrough: true, inlineCompletion: true, argumentCompletion: true, dspCompletion: true, dspPlayback: true, liveMix: true, midiLearn: true, performanceMacros: true, shortcutMenu: true, offlineUpdate: true };
}

let result;
try { result = await test(); }
catch (error) { result = { ok: false, error: error.stack }; }
await fetch("/result", { method: "POST", body: JSON.stringify(result) });
