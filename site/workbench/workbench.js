import { openRepository } from "./repository.js";
import { installCompletions } from "./completions.js";
import { barAtTime, formatPosition, launchLead, nextLaunch } from "./launch.js";

const byId = id => document.getElementById(id);
const score = byId("score");
const status = byId("status");
const diagnostic = byId("diagnostic");
const transport = byId("transport");
const transportPosition = byId("transport-position");
const launch = byId("launch");
const queuedLaunch = byId("queued-launch");
const launchRevision = byId("launch-revision");
const launchPosition = byId("launch-position");
const launchCountdown = byId("launch-countdown");
const guide = byId("guide");
const shortcutMenu = byId("shortcut-menu");
const skipGuide = byId("skip-guide");
const storage = byId("storage");
const showError = byId("show-error");
const fileInput = byId("open-file");
const restoreDraft = byId("restore-draft");
const project = "score";
const numbers = byId("line-numbers");
const highlight = byId("highlight");

let repository;
let storedRevision = null;
let storedSource;
let previousDraft;
let saved = Promise.resolve();
let saveTimer;
let editCount = 0;
let revision;
let checked;
let client;
let requestId = 0;
let work = Promise.resolve();
let audio;
let playing;
let queued;
let generation = 0;
let transportFrame;
let mixerModule;

function compiler() {
  if (client) return client;
  const worker = new Worker(new URL("./compiler.js", import.meta.url), { type: "module" });
  const pending = new Map();
  worker.onmessage = ({ data: { id, result } }) => {
    const waiter = pending.get(id);
    if (!waiter) return;
    pending.delete(id);
    if (result.status === "error") waiter.reject(new Error(result.message));
    else waiter.resolve(result);
  };
  worker.onerror = () => {
    for (const waiter of pending.values()) waiter.reject(new Error("The compiler worker stopped. Check the score again."));
    pending.clear();
    worker.terminate();
    client = undefined;
    checked = undefined;
    revision = undefined;
  };
  client = command => new Promise((resolve, reject) => {
    const id = ++requestId;
    pending.set(id, { resolve, reject });
    worker.postMessage({ id, command });
  });
  return client;
}

function show(state, message = "") {
  status.textContent = state;
  diagnostic.hidden = message.length === 0;
  diagnostic.textContent = message;
  showError.hidden = true;
  score.removeAttribute("aria-invalid");
}

function enqueue(task) {
  const step = work.then(task);
  work = step.catch(error => show("Couldn't complete that action", error.message));
  return work;
}

function position() {
  const before = score.value.slice(0, score.selectionStart);
  const row = before.split("\n").length;
  byId("position").textContent = `${row}:${before.length - before.lastIndexOf("\n")}`;
}

function alignSource() {
  numbers.scrollTop = score.scrollTop;
  highlight.scrollTop = score.scrollTop;
  highlight.scrollLeft = score.scrollLeft;
}

function paintSource() {
  const source = score.value;
  const body = score.closest(".editor-body");
  if (source.length > 32000) {
    body.dataset.highlight = "off";
    highlight.replaceChildren();
    numbers.textContent = "";
    return;
  }
  const decorations = document.createDocumentFragment();
  const tokens = /(?<comment>#[^\n]*)|(?<string>"(?:\\.|[^"\\\n])*"?|'(?:\\.|[^'\\\n])*'?)|(?<keyword>@[\w]+|\b(?:voice|instrument|percussion|bus|use|let|effect|macro|pattern|with|on|synth|section|match|handle|perform)\b)/g;
  let from = 0;
  for (const token of source.matchAll(tokens)) {
    decorations.append(source.slice(from, token.index));
    const span = document.createElement("span");
    span.className = `token-${Object.keys(token.groups).find(key => token.groups[key])}`;
    span.textContent = token[0];
    decorations.append(span);
    from = token.index + token[0].length;
  }
  decorations.append(source.slice(from), "\n");
  highlight.replaceChildren(decorations);
  numbers.textContent = source.split("\n").map((_, index) => index + 1).join("\n");
  body.dataset.highlight = "on";
  alignSource();
}

function drawPhrase(phrase) {
  const chart = byId("phrase-view");
  const notes = byId("phrase-notes");
  chart.hidden = !phrase?.tracks.length;
  if (chart.hidden) return;
  byId("phrase-context").textContent = `${phrase.bpm} bpm`;
  notes.replaceChildren();
  for (const track of phrase.tracks) {
    const row = document.createElement("div");
    row.className = "voice-row";
    const name = document.createElement("div");
    name.className = "voice-name";
    name.textContent = track.voice;
    const strip = document.createElement("div");
    strip.className = "rhythm-strip";
    strip.setAttribute("aria-label", `${track.notes.length} shown notes in ${track.voice}`);
    strip.setAttribute("role", "img");
    const pitches = track.notes.map(note => note[2]);
    const low = Math.min(...pitches);
    const span = Math.max(1, Math.max(...pitches) - low);
    for (const [start, end, pitch] of track.notes) {
      const mark = document.createElement("span");
      mark.className = "rhythm-note";
      const left = Math.max(0, start / phrase.ticks);
      mark.style.left = `${100 * left}%`;
      mark.style.width = `${100 * Math.max(0, end / phrase.ticks - left)}%`;
      mark.style.bottom = `${14 + ((pitch - low) / span) * 58}%`;
      strip.append(mark);
    }
    row.append(name, strip);
    notes.append(row);
  }
}

async function initialize() {
  try {
    const example = await fetch("./first-loop.neu");
    if (!example.ok) throw new Error("The first loop could not load.");
    const source = await example.text();
    if (editCount === 0) score.value = source;
    paintSource();
    position();
    show("Ready to check");
  } catch (error) {
    show("Open a score by pasting its source", error.message);
  }
  try {
    repository = await openRepository("neume-workbench");
    const draft = await repository.load(project);
    storedRevision = draft?.revision ?? null;
    storedSource = draft?.source;
    if (draft && editCount === 0) score.value = draft.source;
    paintSource();
    storage.textContent = draft ? "Draft restored" : "Edits save in this browser";
    position();
    if (editCount > 0) saveDraft();
  } catch (error) {
    storage.textContent = `Draft storage unavailable. ${error.message}`;
  }
}

function saveDraft() {
  clearTimeout(saveTimer);
  if (!repository) return;
  const source = score.value;
  const editedAt = editCount;
  saved = saved.then(async () => {
    if (storedSource !== source) {
      const result = await repository.commit(project, storedRevision, { source, assets: [] });
      storedRevision = result.revision;
      storedSource = source;
    }
    if (editedAt === editCount && source === score.value) storage.textContent = "Draft saved";
  }).catch(error => {
    if (editedAt !== editCount || source !== score.value) return;
    storage.textContent = error.code === "conflict"
      ? "The saved draft changed in another tab. Download this draft to keep it."
      : `Draft could not be saved. ${error.message}`;
  });
}

function edited() {
  editCount += 1;
  paintSource();
  position();
  show("Draft edited");
  if (repository) storage.textContent = "Saving draft…";
  clearTimeout(saveTimer);
  saveTimer = setTimeout(saveDraft, 200);
}

async function checkDraft(source) {
  if (checked?.source !== source) {
    show("Checking…");
    const command = revision === undefined
      ? { operation: "open", label: "score.neu", source }
      : { operation: "replace", expected_document_revision: revision, source };
    const result = await compiler()({ operation: "compile", command });
    revision = result.document.draft.document_revision;
    checked = { source, result };
  }
  const result = checked.result;
  if (source !== score.value) {
    show("Draft edited since the last check");
  } else if (result.status === "rejected") {
    show(`Draft ${revision} needs a change`, result.message);
    score.setAttribute("aria-invalid", "true");
    const location = result.document.diagnostic;
    if (Number.isInteger(location?.byte)) {
      showError.hidden = false;
      showError.textContent = location.row ? `Go to line ${location.row}` : "Go to error";
    }
  } else {
    drawPhrase(result.phrase);
    show(`Draft ${revision} checks · ${result.voices} ${result.voices === 1 ? "voice" : "voices"}`);
  }
  return result;
}

function focusDiagnostic() {
  if (checked?.source !== score.value) return;
  const byte = checked.result.document.diagnostic?.byte;
  if (!Number.isInteger(byte)) return;
  const bytes = new TextEncoder().encode(score.value);
  const offset = new TextDecoder().decode(bytes.subarray(0, byte)).length;
  score.focus();
  score.setSelectionRange(offset, offset);
  position();
}

function paintTransportClock() {
  const now = audio.currentTime;
  const position = formatPosition(playing.grid, barAtTime(playing, now));
  if (transportPosition.textContent !== position) transportPosition.textContent = position;
  if (queued) {
    const tenths = Math.ceil(Math.max(0, queued.at - now) * 10);
    const countdown = `${(tenths / 10).toFixed(1)} s left`;
    if (launchCountdown.textContent !== countdown) launchCountdown.textContent = countdown;
  }
}

function animateTransport() {
  paintTransportClock();
  transportFrame = requestAnimationFrame(animateTransport);
}

function updateTransport() {
  transport.textContent = playing ? `Looping revision ${playing.revision}` : "Stopped";
  transport.toggleAttribute("data-playing", Boolean(playing));
  transportPosition.hidden = !playing;
  queuedLaunch.hidden = !queued;
  launchCountdown.hidden = !queued;
  if (queued) {
    launchRevision.textContent = `Revision ${queued.revision} queued · ${queued.boundary}`;
    launchPosition.textContent = formatPosition(playing.grid, queued.bar, queued.mode);
  } else {
    launchRevision.textContent = "";
    launchPosition.textContent = "";
    launchCountdown.textContent = "";
  }
  if (playing) {
    paintTransportClock();
    transportFrame ??= requestAnimationFrame(animateTransport);
  } else {
    cancelAnimationFrame(transportFrame);
    transportFrame = undefined;
    transportPosition.textContent = "";
  }
}

function playbackReceipt(operation, revision, send = client) {
  if (!send || client !== send) return;
  send({ operation, revision }).catch(error => {
    if (client === send) show("Couldn't record playback state", error.message);
  });
}

async function prepareMixer(pcm) {
  mixerModule ??= audio.audioWorklet.addModule(new URL("./mixer.js", import.meta.url))
    .catch(error => { mixerModule = undefined; throw error; });
  await mixerModule;
  const node = new AudioWorkletNode(audio, "neume-live-mix", {
    outputChannelCount: [2],
    processorOptions: {
      module: pcm.module,
      plan: new TextEncoder().encode(JSON.stringify(pcm.mix)),
      frames: pcm.frames,
      stems: pcm.samples.length / (2 * pcm.frames),
    },
  });
  try {
    await new Promise((resolve, reject) => {
      node.onprocessorerror = () => reject(new Error("Could not prepare the live mixer."));
      node.port.onmessage = ({ data }) => { if (data === "ready") resolve(); };
      node.port.postMessage({ samples: pcm.samples }, [pcm.samples.buffer]);
    });
    node.onprocessorerror = () => {
      if (playing?.mixer === node || queued?.mixer === node) {
        stop();
        show("Live mixer stopped", "Press Play to prepare the loop again.");
      }
    };
    return node;
  } catch (error) {
    closeMixer(node);
    throw error;
  }
}

function closeMixer(node) {
  if (!node) return;
  node.disconnect();
  node.port.postMessage({ close: true });
  node.port.close();
}

function displayMix(loop) {
  const notice = byId("mix-notice");
  notice.hidden = !loop?.mixNotice;
  notice.textContent = loop?.mixNotice ?? "";
  const panel = byId("live-mix");
  const controls = byId("mix-controls");
  const reset = byId("reset-mix");
  controls.replaceChildren();
  panel.hidden = !loop?.mixer;
  reset.onclick = null;
  if (panel.hidden) return;
  const restore = [];
  const labels = new Map();
  loop.controls.forEach(({ label, value, target }, index) => {
    const send = target.kind === "track_send" || target.kind === "group_send";
    const number = (labels.get(label) ?? 0) + 1;
    labels.set(label, number);
    const name = number === 1 ? label : label + " (" + number + ")";
    const row = document.createElement("label");
    const slider = document.createElement("input");
    const readout = document.createElement("span");
    readout.className = "mix-value";
    slider.type = "range";
    slider.min = send ? -90 : 0;
    slider.max = send ? Math.max(12, value) : 0.97;
    slider.step = send ? 0.1 : 0.01;
    slider.setAttribute("aria-label", name);
    function display(level) {
      slider.value = level;
      readout.textContent = send
        ? (level <= -90 ? "Off" : level.toFixed(1) + " dB")
        : Math.round(level * 100) + "%";
      slider.setAttribute("aria-valuetext", readout.textContent);
    }
    function adjust(level) {
      if (playing !== loop) return;
      display(level);
      loop.mixer.port.postMessage({ index, value: level });
    }
    display(value);
    slider.addEventListener("input", () => adjust(slider.valueAsNumber));
    restore.push(() => adjust(value));
    row.append(name, readout, slider);
    controls.append(row);
  });
  reset.onclick = () => restore.forEach(resetControl => resetControl());
}

function startQueued() {
  playing = queued;
  queued = undefined;
  playing.settled?.();
  displayMix(playing);
  updateTransport();
  playbackReceipt("sounding", playing.revision, playing.compiler);
}

function play() {
  const source = score.value;
  const issued = ++generation;
  const mode = launch.value;
  const boundary = launch.selectedOptions[0].textContent.toLowerCase();
  let unlocked;
  try {
    audio ??= new AudioContext();
    unlocked = audio.resume();
  } catch (error) {
    show("Audio unavailable", error.message);
    return;
  }
  unlocked.catch(() => {}); // Report the failure when this action reaches the queue.
  enqueue(async () => {
    await unlocked;
    if (issued !== generation) return;
    const result = await checkDraft(source);
    if (result.status !== "compiled" || issued !== generation) return;
    show("Preparing the stereo loop…");
    const pcm = await compiler()({ operation: "render", sample_rate: audio.sampleRate, live: Boolean(audio.audioWorklet) });
    if (issued !== generation) return;
    const buffer = audio.createBuffer(pcm.mix ? 1 : 2, pcm.frames, pcm.sample_rate);
    const mixer = pcm.mix ? await prepareMixer(pcm) : null;
    if (issued !== generation) return closeMixer(mixer);
    if (mixer) {
      // Use the existing sample-accurate start/stop scheduling as a gate.
      buffer.getChannelData(0).fill(1);
    } else {
      const left = buffer.getChannelData(0);
      const right = buffer.getChannelData(1);
      for (let frame = 0; frame < pcm.frames; frame += 1) {
        left[frame] = pcm.samples[2 * frame];
        right[frame] = pcm.samples[2 * frame + 1];
      }
    }
    if (queued && queued.at <= audio.currentTime) startQueued();
    if (queued && queued.at <= audio.currentTime + launchLead) {
      // The audio thread may already have committed this handoff.
      // Let it finish, then schedule from the newly sounding loop.
      await new Promise(resolve => { queued.settled = resolve; });
      if (issued !== generation) return closeMixer(mixer);
    }
    const node = audio.createBufferSource();
    node.buffer = buffer;
    node.loop = true;
    const gain = audio.createGain();
    gain.gain.value = 0.55;
    if (mixer) node.connect(mixer).connect(gain);
    else node.connect(gain);
    gain.connect(audio.destination);
    node.addEventListener("ended", () => {
      node.disconnect();
      gain.disconnect();
      closeMixer(mixer);
      if (playing?.node === node && queued) startQueued();
    }, { once: true });
    const now = audio.currentTime;
    const { at, bar } = nextLaunch(playing, mode, now);
    node.start(at);
    queued?.node.stop();
    playing?.node.stop(at);
    const { revision, frames, sample_rate, grid } = pcm;
    queued = { node, at, bar, revision, frames, sample_rate, grid, mode, boundary, compiler: client,
      mixer, controls: pcm.mix?.controls, mixNotice: pcm.mix_notice };
    playbackReceipt("queue_playback", revision);
    if (at === now) startQueued();
    else updateTransport();
    if (source === score.value) show(`Draft ${pcm.revision} checks`);
    else show("Draft edited since the last check");
  });
}

function stop() {
  generation += 1;
  if (playing || queued) playbackReceipt("stop_playback");
  playing?.node.stop();
  queued?.node.stop();
  queued?.settled?.();
  playing = undefined;
  queued = undefined;
  displayMix(null);
  updateTransport();
}

function download() {
  const url = URL.createObjectURL(new Blob([score.value], { type: "text/plain;charset=utf-8" }));
  const link = document.createElement("a");
  link.download = "score.neu";
  link.href = url;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

async function openFile() {
  const file = fileInput.files?.[0];
  fileInput.value = "";
  if (!file) return;
  const current = score.value;
  try {
    if (file.size > 4 * 1024 * 1024) throw new Error("The score exceeds the compiler's 4 MiB source limit.");
    const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
    if (text.length > 1024 * 1024) throw new Error("The score exceeds this browser repository's source limit.");
    if (score.value !== current) throw new Error("The draft changed while the file was loading. Open it again to replace the draft.");
    saveDraft();
    previousDraft = current;
    score.value = text;
    score.setSelectionRange(0, 0);
    score.focus();
    restoreDraft.hidden = false;
    edited();
    show(`Opened ${file.name}`);
  } catch (error) {
    show("Couldn't open the score", error.message);
  }
}

function restorePreviousDraft() {
  if (previousDraft === undefined) return;
  const current = score.value;
  score.value = previousDraft;
  previousDraft = current;
  score.focus();
  edited();
  show("Previous draft restored");
}

function guidePreference() {
  try { return localStorage.getItem("neume.skipGuide") === "yes"; }
  catch { return false; }
}

byId("play").addEventListener("click", play);
byId("stop").addEventListener("click", stop);
try {
  const savedLaunch = localStorage.getItem("neume.launch");
  if (Array.from(launch.options).some(option => option.value === savedLaunch)) launch.value = savedLaunch;
} catch { /* Launch preferences are optional. */ }
launch.addEventListener("change", () => {
  try { localStorage.setItem("neume.launch", launch.value); }
  catch { /* Playback still uses the selected launch boundary. */ }
});
byId("check").addEventListener("click", () => {
  const source = score.value;
  enqueue(() => checkDraft(source));
});
const completions = installCompletions(score, command => compiler()(command), (previous, restore) => {
  if (restore) {
    previousDraft = previous;
    restoreDraft.hidden = false;
  }
  edited();
});
byId("complete").addEventListener("click", completions.show);
showError.addEventListener("click", focusDiagnostic);
byId("open").addEventListener("click", () => fileInput.click());
fileInput.addEventListener("change", openFile);
restoreDraft.addEventListener("click", restorePreviousDraft);
byId("download").addEventListener("click", download);
byId("help").addEventListener("click", () => guide.showModal());
score.addEventListener("input", edited);
score.addEventListener("scroll", alignSource);
score.addEventListener("blur", saveDraft);
document.addEventListener("selectionchange", () => {
  if (document.activeElement === score) position();
});
guide.addEventListener("close", () => {
  try { localStorage.setItem("neume.skipGuide", skipGuide.checked ? "yes" : "no"); }
  catch { /* Guide preferences are optional. */ }
  score.focus();
});
function showShortcuts() {
  completions.dismiss();
  if (!shortcutMenu.open && !guide.open) shortcutMenu.showModal();
}

async function registerOffline(initialized) {
  const update = byId("workbench-update");
  const workers = navigator.serviceWorker;
  const workerUrl = new URL("./offline.js", window.location.href).href;
  const controlsWorkbench = () => workers.controller?.scriptURL === workerUrl;
  let controlled = controlsWorkbench();
  let reloadRequested = false;

  async function saveForReload() {
    await initialized;
    saveDraft();
    await saved;
    if (editCount === 0 || storedSource === score.value) return true;
    show("Draft still open", "Download your draft before reloading the workbench.");
    update.disabled = false;
    return false;
  }

  workers.addEventListener("controllerchange", async () => {
    if (reloadRequested) {
      reloadRequested = false;
      if (await saveForReload()) window.location.reload();
    } else if (controlled && controlsWorkbench()) {
      update.hidden = false;
    }
    controlled = controlsWorkbench();
  });
  const registration = await workers.register("./offline.js", { updateViaCache: "none" });
  const watchInstall = () => {
    const worker = registration.installing;
    if (!worker || !controlsWorkbench()) return;
    worker.addEventListener("statechange", () => {
      if (worker.state === "installed") update.hidden = false;
    });
  };
  watchInstall();
  registration.addEventListener("updatefound", watchInstall);
  if (registration.waiting && controlsWorkbench()) update.hidden = false;
  window.addEventListener("focus", () => {
    registration.update().catch(() => {}); // Offline is a normal operating mode.
  });

  update.addEventListener("click", async () => {
    update.disabled = true;
    if (!await saveForReload()) return;
    const worker = registration.waiting;
    if (worker) {
      reloadRequested = true;
      worker.postMessage("activate-update");
    } else {
      window.location.reload();
    }
  });
}

byId("shortcuts").addEventListener("click", showShortcuts);
document.addEventListener("keydown", event => {
  if (guide.open || shortcutMenu.open || event.repeat || event.isComposing) return;
  if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
    event.preventDefault();
    play();
  } else if (event.key === "Escape") {
    stop();
  } else if ((event.code === "Slash" && event.altKey && event.shiftKey)
      || (event.key === "?" && document.activeElement !== score)) {
    event.preventDefault();
    showShortcuts();
  } else if (event.code === "Slash" && event.altKey && document.activeElement === score) {
    event.preventDefault();
    completions.show();
  }
});

skipGuide.checked = guidePreference();
if (!skipGuide.checked) guide.showModal();
const initialized = initialize();
if ("serviceWorker" in navigator) {
  registerOffline(initialized).catch(() => {
    storage.title = "Offline startup is unavailable for this page.";
  });
}
