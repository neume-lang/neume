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
  const source = await (await fetch("/workbench/first-loop.neu")).text();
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
    const audio = await exchange({ operation: "render", sample_rate: 44100 });
    expect(audio.status === "rendered", "worker rendered a stereo loop");
    expect(audio.samples.length === 2 * audio.frames, "PCM length matches the render report");
    expect(audio.samples.every(Number.isFinite), "PCM samples are finite");
    expect(audio.samples.some(sample => Math.abs(sample) > 0.00001), "PCM includes audible samples");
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
