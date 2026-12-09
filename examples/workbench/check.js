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
    return audio.frames;
  } finally {
    worker.terminate();
  }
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
  get("play").click();
  await until(
    () => get("transport").textContent === "Looping revision 1",
    () => `Playback failed. ${get("status").textContent} ${get("diagnostic").textContent}`,
  );
  const source = get("score").value;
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
  get("stop").click();
  expect(get("transport").textContent === "Stopped", "Stop clears the playing state");

  await until(() => get("storage").textContent === "Draft saved", () => get("storage").textContent);
  await frame.contentWindow.navigator.serviceWorker.ready;
  await until(
    () => frame.contentWindow.navigator.serviceWorker.controller,
    () => "the offline worker did not take control",
  );
  await fetch("/disable-workbench-network");
  frame.contentWindow.location.reload();
  await until(
    () => read()("storage")?.textContent === "Draft restored",
    () => "the draft did not reopen with the network disabled",
  );
  get = read();
  expect(get("score").value === badDraft, "offline reload retains exact draft text");
  expect(!get("guide").open, "the walkthrough preference survives the reload");
  get("check").click();
  await until(() => get("diagnostic").textContent.includes("error[E_PARSE]"), () => "the compiler did not restart offline");
  return { ok: true, framesAt44100: frames, retainedPlayback: true, offlineDraft: true,
    walkthrough: true, inlineCompletion: true, shortcutMenu: true };
}

let result;
try { result = await test(); }
catch (error) { result = { ok: false, error: error.stack }; }
await fetch("/result", { method: "POST", body: JSON.stringify(result) });
