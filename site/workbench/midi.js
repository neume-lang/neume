// MIDI access belongs to this page. Only the sounding revision receives moves.
// Remember learned addresses by port and musical destination, never track index.
const byId = id => document.getElementById(id);
const enable = byId("enable-midi");
const ports = byId("midi-input");
const status = byId("midi-status");
const learned = new Map();
const byCC = new Map();
let access;
let selected;
let input;
let active;
let learning;
let targets = [];

function listen(port) {
  if (input === port) return;
  learning = undefined;
  if (input) {
    active?.mixer.port.postMessage({ releaseMidi: true });
    input.onmidimessage = null;
    input.close().catch(() => {});
  }
  input = port;
  if (!port) return;
  port.onmidimessage = message => {
    if (port === input) receive(message.data);
  };
  port.open().catch(() => {
    if (input === port) {
      selected = "";
      refresh();
      status.textContent = "Couldn’t open this MIDI port. Try another input.";
    }
  });
}

function refresh() {
  const available = access && active
    ? Array.from(access.inputs.values()).filter(port => port.state === "connected") : [];
  if (selected === undefined && available.length === 1) selected = available[0].id;
  ports.replaceChildren(new Option(available.length ? "Choose MIDI input" : "Waiting for a MIDI input", ""));
  for (const port of available) ports.add(new Option(port.name || port.id, port.id));
  const port = available.find(port => port.id === selected);
  ports.value = port?.id ?? "";
  ports.hidden = !access;
  ports.disabled = !available.length;
  enable.setAttribute("aria-pressed", Boolean(access));
  listen(port);
  redraw();
}

ports.onchange = () => {
  selected = ports.value;
  refresh();
};

enable.onclick = async () => {
  if (access) {
    access.onstatechange = null;
    access = undefined;
    refresh();
    return;
  }
  if (!navigator.requestMIDIAccess) {
    status.textContent = "Web MIDI unavailable. Try a MIDI-enabled browser on HTTPS or localhost.";
    return;
  }
  enable.disabled = true;
  try {
    const granted = await navigator.requestMIDIAccess({ sysex: false });
    if (!active) return;
    access = granted;
    access.onstatechange = refresh;
    refresh();
  } catch {
    status.textContent = "MIDI unavailable. Allow MIDI for this site and try again.";
  } finally {
    enable.disabled = false;
  }
};

function channelText({ channel, cc }) {
  return (channel ? "Ch " + channel + " · " : "") + "CC " + cc;
}

function redraw() {
  // Match port names and resolve overrides once per patch change.
  byCC.clear();
  status.textContent = learning ? "Turn a knob for " + learning.name
    : input ? "Choose Learn, then turn a knob." : "";
  for (const target of targets) {
    const { learn, clear, badge, score } = target;
    const binding = learned.get(target.key());
    const mapping = binding ?? score;
    if (input && mapping && (!mapping.port || input.name?.toLowerCase().includes(mapping.port.toLowerCase()))) {
      if (!byCC.has(mapping.cc)) byCC.set(mapping.cc, []);
      byCC.get(mapping.cc).push({ target, channel: mapping.channel });
    }
    learn.hidden = !input;
    learn.textContent = target === learning ? "Cancel" : "Learn";
    learn.setAttribute("aria-label", learn.textContent + " MIDI for " + target.name);
    learn.setAttribute("aria-pressed", target === learning);
    clear.hidden = !binding;
    badge.textContent = binding ? channelText(binding) : score
      ? [score.port, channelText(score)].filter(Boolean).join(" · ") : "";
    if (target.move.downbeat) badge.textContent += " · downbeat";
  }
}

function receive(data) {
  if (!active || data.length !== 3 || (data[0] & 240) !== 176 || data[1] > 127 || data[2] > 127) return;
  const channel = (data[0] & 15) + 1;
  const [, cc, value] = data;
  if (learning) {
    learned.set(learning.key(), { channel, cc });
    learning = undefined;
    redraw();
  }
  const moves = [];
  for (const { target, channel: filter } of byCC.get(cc) ?? []) {
    if (filter && filter !== channel) continue;
    target.show?.(value);
    moves.push({ ...target.move, cc: value, midi: true });
  }
  status.textContent = channelText({ channel, cc }) + " · " + value + (moves.length ? "" : " · unassigned");
  if (moves.length) active.mixer.port.postMessage({ moves });
}

function addTarget(parent, name, id, move, score, show) {
  const row = document.createElement("div");
  row.className = "mix-row";
  const label = document.createElement("label");
  const value = document.createElement("span");
  value.className = "mix-value";
  const slider = document.createElement("input");
  slider.type = "range";
  slider.setAttribute("aria-label", name);
  label.append(name, value, slider);
  const options = document.createElement("div");
  options.className = "mix-map";
  const badge = document.createElement("span");
  const learn = document.createElement("button");
  const clear = document.createElement("button");
  learn.type = clear.type = "button";
  clear.setAttribute("aria-label", "Clear MIDI assignment for " + name);
  clear.textContent = "Clear";
  const key = () => JSON.stringify([input?.id, ...id]);
  const target = { name, key, move, score, show, learn, clear, badge };
  targets.push(target);
  learn.onclick = () => {
    learning = learning === target ? undefined : target;
    redraw();
  };
  clear.onclick = () => {
    learned.delete(key());
    if (move.downbeat) active?.mixer.port.postMessage({ releaseMidi: true, id: move.id });
    learning = undefined;
    redraw();
  };
  options.append(badge, learn, clear);
  row.append(label, options);
  parent.append(row);
  return { slider, value };
}

export function cancelLearn() {
  if (!learning) return false;
  learning = undefined;
  redraw();
  return true;
}

export function displayMix(loop) {
  learning = undefined;
  targets = [];
  active = loop?.mixer ? loop : undefined;
  const notice = byId("mix-notice");
  notice.hidden = !loop?.mixNotice;
  notice.textContent = loop?.mixNotice ?? "";
  const controls = byId("mix-controls");
  const gestures = byId("mix-gestures");
  const reset = byId("reset-mix");
  gestures.replaceChildren();
  controls.replaceChildren();
  byId("live-mix").hidden = !active;
  reset.onclick = null;
  if (!active) return refresh();

  const names = new Map();
  const unique = label => {
    const n = (names.get(label) ?? 0) + 1;
    names.set(label, n);
    return n === 1 ? label : label + " (" + n + ")";
  };
  const addresses = new Map();
  const keys = loop.controls.map(({ host, parameter }) => {
    const key = host + ".'" + parameter;
    if (!addresses.has(key)) addresses.set(key, { count: 0, next: 1 });
    addresses.get(key).count++;
    return key;
  });
  let serial = 0;
  const edits = [];
  const displays = loop.controls.map(({ label, value, target, host, parameter }, index) => {
    const send = target.kind === "track_send" || target.kind === "group_send";
    const name = unique(label);
    const { slider, value: readout } = addTarget(controls, name, ["level", host, parameter, name], { index });
    const address = addresses.get(keys[index]);
    const suffix = address.count > 1 ? "." + address.next++ : "";
    slider.title = keys[index] + suffix + "'";
    slider.min = send ? -90 : 0;
    slider.max = send ? Math.max(12, value) : 0.97;
    slider.step = send ? 0.1 : 0.01;
    function display(level) {
      slider.value = level;
      readout.textContent = send
        ? (level <= -90 ? "Off" : level.toFixed(1) + " dB")
        : Math.round(level * 100) + "%";
      slider.setAttribute("aria-valuetext", readout.textContent);
    }
    display(value);
    slider.oninput = () => {
      if (active !== loop) return;
      const level = slider.valueAsNumber;
      display(level);
      edits[index] = ++serial;
      loop.mixer.port.postMessage({ index, value: level, serial });
    };
    return display;
  });

  const resetGestures = [];
  loop.routes.forEach(({ name, source, port, gestures: inputs, outputs }, route) => {
    inputs.forEach((g, gesture) => {
      const label = unique(name ? name + " · " + g.label : source + " · " + loop.controls[outputs[0]].label);
      const move = { route, gesture, downbeat: g.downbeat, id: targets.length };
      function show(cc) {
        slider.value = cc ?? 0;
        value.textContent = cc ?? "–";
        slider.setAttribute("aria-valuetext", cc === undefined ? "Waiting for input" : String(cc));
      }
      const { slider, value } = addTarget(gestures, label, ["route", source, label], move, { ...g, port }, show);
      slider.max = 127;
      slider.title = outputs.map(index => loop.controls[index].label).join(", ");
      slider.oninput = () => {
        if (active !== loop) return;
        const cc = slider.valueAsNumber;
        show(cc);
        loop.mixer.port.postMessage({ moves: [{ ...move, cc }] });
      };
      show();
      resetGestures.push(() => show());
    });
  });

  // Older worklet receipts must not undo a newer slider drag or reset.
  loop.mixer.port.onmessage = ({ data }) => {
    if (active !== loop) return;
    function update(index, level) {
      if (!(edits[index] > data.serial)) displays[index](level);
    }
    if (data.levels) loop.routes[data.route].outputs.forEach((index, i) => update(index, data.levels[i]));
    else update(data.index, data.value);
  };
  reset.onclick = () => {
    if (active !== loop) return;
    serial++;
    const reset = loop.controls.map(({ value }, index) => {
      edits[index] = serial;
      displays[index](value);
      return value;
    });
    resetGestures.forEach(clear => clear());
    loop.mixer.port.postMessage({ reset, serial });
  };
  refresh();
}
