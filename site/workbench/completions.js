const language = {
  directive: [
    ["bpm", "Set the starting tempo in beats per minute."],
    ["bars", "Set the number of bars used for the score's arrangement."],
    ["cycle", "Choose the grouped pulse cycle used for bar and cycle boundaries."],
    ["root", "Choose the reference pitch for degree patterns."],
    ["scale", "Name the scale or modal frame used by degree patterns."],
    ["tuning", "Choose how the score's pitches are tuned."],
  ],
  declaration: [
    ["voice", "Name a musical part and give it a note pattern."],
    ["instrument", "Declare a playable instrument that voices can share."],
    ["bus", "Declare a destination for voices and their processing."],
    ["let", "Name a value so you can reuse it elsewhere in the score."],
    ["use", "Bring a musical package into the score."],
    ["section", "Choose which voices play through a range of bars or cycles."],
    ["effect", "Declare a typed operation a score can request from a handler."],
    ["macro", "Turn a typed score function into a reusable performance control."],
  ],
  transform: [
    ["transpose", "Shift every note by a given number of semitones.", true],
    ["reverse", "Reverse the timing order of events in a pattern.", true],
    ["rotate", "Move the origin of the pattern around its cycle.", true],
    ["humanize", "Vary note timing and velocity with the score's random seed.", true],
  ],
  expression: [
    ["pattern", "Write successive cycles of mini-notation as an explicit pattern."],
    ["axis", "Name a finite set of positions, roles, or other musical coordinates.", true],
    ["family", "Give every position of an axis a value.", true],
    ["index_map", "Map positions of one finite axis to positions of another.", true],
    ["reindex", "Read a family through an index map to rearrange its positions.", true],
    ["degree_grid", "Turn an indexed family of degrees into a note pattern.", true],
    ["field_lens", "Focus on a record field so it can be read or changed independently.", true],
    ["compose_lenses", "Join two lenses to focus through a nested structure.", true],
    ["view", "Read the value at a lens's focus.", true],
    ["set", "Replace the focused value and keep the surrounding structure.", true],
    ["over", "Apply a function to the focused value.", true],
    ["handle", "Supply a handler for the effects used by a computation.", true],
  ],
};

function insideLiteral(text) {
  let quote = null;
  let escaped = false;
  for (const character of text) {
    if (escaped) { escaped = false; continue; }
    if (character === "\\" && quote) { escaped = true; continue; }
    if (character === quote) quote = null;
    else if (!quote && (character === "'" || character === '"')) quote = character;
    else if (!quote && character === "#") return true;
  }
  return quote !== null;
}

function cursorContext(source, cursor, end) {
  const startOfLine = source.lastIndexOf("\n", cursor - 1) + 1;
  const line = source.slice(startOfLine, cursor);
  const prefix = line.match(/[a-zA-Z_][\w.-]*$/)?.[0] ?? "";
  const lead = line.slice(0, line.length - prefix.length);
  const start = cursor - prefix.length;
  const suffix = source.slice(end).match(/^[\w.-]*/)[0];

  let kind;
  if (/\bsynth\s+[:']$/.test(lead)) kind = "preset";
  else if (/^\s*@tuning\s+[:']?$/.test(lead)) kind = "tuning";
  else if (insideLiteral(lead)) return null;
  else if (/^\s*@\s*$/.test(lead)) kind = "directive";
  else if (/^\s*use\s+$/.test(lead)) kind = "package";
  else if (/^\s*voice\s+\w+\s+on\s+$/.test(lead)) kind = "bus";
  else if (/\|>\s*$/.test(lead)) kind = "transform";
  else if (/^\s*$/.test(lead)) kind = "declaration";
  else if (/[=(,\[]/.test(lead)) kind = "expression";
  else return null;
  return { kind, prefix, source, cursor, start, end: end + suffix.length };
}

function languageItems({ kind, prefix }) {
  const entries = language[kind] ?? [];
  return entries.filter(([name]) => name.startsWith(prefix)).map(([name, summary, call]) => ({
    name: kind === "directive" ? `@${name}` : name,
    insert: name + (call ? "()" : kind === "directive" || kind === "declaration" ? " " : ""),
    kind: kind === "directive" ? "Directive" : (call ? "Operation" : "Syntax"),
    summary,
    caretBack: call ? 1 : 0,
  }));
}

function importOffset(source) {
  let offset = 0;
  for (const line of source.split("\n")) {
    if (!/^(?:\s*$|\s*#|\s*@|\s*use\s)/.test(line)) break;
    offset += line.length + 1;
  }
  return Math.min(offset, source.length);
}

export function installCompletions(editor, query, onEdit) {
  const menu = document.getElementById("inline-completions");
  const list = document.getElementById("completion-options");
  const details = document.getElementById("completion-detail");
  const announcement = document.getElementById("completion-announcement");
  const measure = document.createElement("canvas").getContext("2d");
  const keyboardContext = new Set(["expression", "transform", "preset", "tuning", "package", "bus"]);
  let active = 0;
  let entries = [];
  let position;
  let sequence = 0;
  let timer;

  function dismiss() {
    clearTimeout(timer);
    sequence += 1;
    entries = [];
    menu.hidden = true;
    editor.removeAttribute("aria-activedescendant");
  }

  function valid(context) {
    return editor.value === context.source && editor.selectionStart === context.cursor;
  }

  function place() {
    if (menu.hidden || !position) return;
    const before = editor.value.slice(0, position.cursor).split("\n");
    const style = getComputedStyle(editor);
    const lineHeight = Number.parseFloat(style.lineHeight);
    const line = before[before.length - 1].replaceAll("\t", "    ");
    if (measure) measure.font = `${style.fontSize} ${style.fontFamily}`;
    const x = (measure?.measureText(line).width ?? line.length * 9)
      + Number.parseFloat(style.paddingLeft) - editor.scrollLeft;
    const pane = editor.closest(".editor");
    const editorTop = editor.getBoundingClientRect().top - pane.getBoundingClientRect().top;
    const maxX = Math.max(8, pane.clientWidth - menu.offsetWidth - 8);
    const rowTop = editorTop + Number.parseFloat(style.paddingTop)
      + (before.length - 1) * lineHeight - editor.scrollTop;
    const below = rowTop + lineHeight + 3;
    const candidate = below + menu.offsetHeight + 8 < pane.clientHeight
      ? below : Math.max(editorTop + 4, rowTop - menu.offsetHeight - 3);
    menu.style.left = `${Math.min(maxX, Math.max(8, x))}px`;
    menu.style.top = `${Math.max(editorTop + 4, candidate)}px`;
  }

  function select(index) {
    const chosen = entries[index];
    if (!chosen) return;
    active = index;
    for (const [row, element] of Array.from(list.children).entries()) {
      element.setAttribute("aria-selected", String(row === index));
      if (row !== index) continue;
      if (element.offsetTop < list.scrollTop) list.scrollTop = element.offsetTop;
      const bottom = element.offsetTop + element.offsetHeight;
      if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
    }
    editor.setAttribute("aria-activedescendant", `completion-${active}`);
    details.replaceChildren();
    const name = document.createElement("strong");
    name.textContent = chosen.name ?? chosen.insert;
    const summary = document.createElement("p");
    summary.textContent = chosen.summary;
    details.append(name, summary);
    if (chosen.detail || chosen.import) {
      const detail = document.createElement("p");
      detail.className = "completion-note";
      detail.textContent = [chosen.detail, chosen.import && `Adds ${chosen.import}.`].filter(Boolean).join(" ");
      details.append(detail);
    }
    announcement.textContent = `${index + 1} of ${entries.length}. ${name.textContent}. ${chosen.summary}`;
    place();
  }

  function accept(index = active) {
    if (!entries[index] || !valid(position)) return dismiss();
    const entry = entries[index];
    const context = position;
    const before = editor.value;
    let inserted = entry.insert;
    if (entry.caretBack && before.slice(context.end).startsWith("(")) inserted = inserted.slice(0, -2);
    editor.setRangeText(inserted, context.start, context.end, "end");
    let caret = editor.selectionStart - (inserted.endsWith("()") ? (entry.caretBack ?? 0) : 0);
    if (entry.import) {
      const at = importOffset(before);
      const addition = `${entry.import}\n`;
      editor.setRangeText(addition, at, at, "preserve");
      if (at <= caret) caret += addition.length;
    }
    editor.focus();
    editor.setSelectionRange(caret, caret);
    dismiss();
    onEdit(before, Boolean(entry.import));
  }

  function render(context, options, force) {
    if (!valid(context)) return;
    const previouslySelected = position?.source === context.source && position.cursor === context.cursor
      ? entries[active]?.insert : undefined;
    position = context;
    entries = options.filter((entry, index) => options.findIndex(other => other.insert === entry.insert) === index)
      .filter(entry => force || (entry.name ?? entry.insert) !== (context.kind === "directive" ? `@${context.prefix}` : context.prefix))
      .slice(0, 12);
    if (!entries.length) {
      menu.hidden = true;
      editor.removeAttribute("aria-activedescendant");
      if (force) announcement.textContent = "No suggestions at this position.";
      return;
    }
    list.replaceChildren();
    for (const [index, entry] of entries.entries()) {
      const item = document.createElement("li");
      item.id = `completion-${index}`;
      item.setAttribute("role", "option");
      const name = document.createElement("span");
      name.textContent = entry.name ?? entry.insert;
      const kind = document.createElement("small");
      kind.textContent = entry.kind;
      item.append(name, kind);
      item.addEventListener("pointerdown", event => event.preventDefault());
      item.addEventListener("pointerenter", () => select(index));
      item.addEventListener("click", () => accept(index));
      list.append(item);
    }
    menu.hidden = false;
    select(Math.max(0, entries.findIndex(entry => entry.insert === previouslySelected)));
  }

  async function request(force = false) {
    const id = ++sequence;
    const context = cursorContext(editor.value, editor.selectionStart, editor.selectionEnd);
    if (!context || (!force && !context.prefix && context.kind !== "directive")) {
      dismiss();
      if (force) announcement.textContent = "No suggestions at this position.";
      return;
    }
    const quick = languageItems(context);
    render(context, quick, force);
    if (!keyboardContext.has(context.kind)) return;
    try {
      const reply = await query({
        operation: "complete",
        source: context.source,
        prefix: context.prefix,
        cursor: new TextEncoder().encode(context.source.slice(0, context.cursor)).length,
        context: context.kind,
      });
      if (id === sequence && document.activeElement === editor) render(context, [...quick, ...reply.items], force);
    } catch {
      if (id === sequence && force && !quick.length) announcement.textContent = "Package suggestions are unavailable.";
    }
  }

  editor.addEventListener("input", () => {
    dismiss();
    timer = setTimeout(() => request(), 120);
  });
  editor.addEventListener("keydown", event => {
    if (menu.hidden || event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      select(Math.max(0, Math.min(entries.length - 1, active + (event.key === "ArrowDown" ? 1 : -1))));
    } else if ((event.key === "Tab" && !event.shiftKey) || event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      accept();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    }
  });
  editor.addEventListener("scroll", place);
  editor.addEventListener("blur", dismiss);
  document.addEventListener("selectionchange", () => {
    if (!menu.hidden && document.activeElement === editor && !valid(position)) dismiss();
  });

  return {
    show() {
      clearTimeout(timer);
      editor.focus();
      request(true);
    },
    dismiss,
  };
}
