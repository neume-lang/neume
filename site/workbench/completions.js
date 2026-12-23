function literalAtCursor(text) {
  let open = null;
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index];
    if (open) {
      if (open.character === character || character === "\n") open = null;
      else if (character === "\\" && open.character !== "#") index += 1;
      continue;
    }
    if (character === "'" || character === '"') open = { character, index };
    else if (character === "#") open = { character, index };
    else if (text.startsWith("/*", index)) {
      const end = text.indexOf("*/", index + 2);
      if (end === -1) return { character: "#", index };
      index = end + 1;
    }
  }
  return open;
}

function miniContext(source, cursor, end, line, open) {
  const content = line.slice(open.index + 1);
  const prefix = content.match(/(?:[*/@]\d*|[\^?][\w+-]*|[a-zA-Z_]\w*)$/)?.[0] ?? "";
  const lead = content.slice(0, content.length - prefix.length);
  const trailing = source.slice(end).match(/^[\w+-]*/)[0];
  const depth = [...lead].reduce((sum, token) => sum + (token === "[" ? 1 : token === "]" ? -1 : 0), 0);
  return { kind: "mini", prefix, source, cursor, start: cursor - prefix.length,
    end: end + (prefix ? trailing.length : 0), depth, afterAtom: /[\w?~\]]$/.test(lead) };
}

function cursorContext(source, cursor, end) {
  const startOfLine = cursor === 0 ? 0 : source.lastIndexOf("\n", cursor - 1) + 1;
  const line = source.slice(startOfLine, cursor);
  const literal = literalAtCursor(source.slice(0, cursor));
  if (literal?.character === "#") return null;
  const target = line.match(/^(?:\s*route\s+\w+\s+cc\s+\d+(?:\s+channel\s+\d+)?|\s+\w+)\s*->\s*([\w.']*)$/);
  if (target && (line.trimStart().startsWith("route ") ||
      /^route\s+\w+\s+->\s+macro\s+\w+\s+where\s*$/.test(
        source.slice(0, startOfLine).split("\n").findLast(row => /^\S/.test(row) && !row.startsWith("#")) ?? ""))) {
    const prefix = target[1];
    return { kind: "mix_target", prefix, source, cursor, start: cursor - prefix.length,
      end: end + source.slice(end).match(/^[\w.']*/)[0].length, automatic: true };
  }
  const kit = line.match(/^\s*(?:instrument|percussion)\s+\w+\s*=\s*kit\s*\{[^}]*$/);
  if (kit) {
    const entry = line.slice(Math.max(line.lastIndexOf("{"), line.lastIndexOf(",")) + 1);
    const partial = entry.match(/^\s*(?:\w+\s*:\s*([:']?))?(\w*)$/);
    if (partial) {
      const [, marker, prefix] = partial;
      const kind = marker === undefined ? "kit_stroke" : "kit_preset";
      const suffix = source.slice(end).match(/^\w*/)[0];
      return { kind, marker, prefix, source, cursor, start: cursor - prefix.length, end: end + suffix.length };
    }
  }
  const catalog = line.match(/^\s*@(scale|tuning|cycle)\s+([:']?)([\w-]*)$/);
  if (catalog) {
    const [, kind, marker, prefix] = catalog;
    const suffix = source.slice(end).match(/^[\w-]*/)[0];
    return { kind, marker, prefix, source, cursor, start: cursor - prefix.length, end: end + suffix.length };
  }
  const prefix = line.match(/@[\w-]*$|[a-zA-Z0-9_][\w.-]*$|-\d[\d.]*$|(?<=[(,=\[]\s*)-$/)?.[0] ?? "";
  const lead = line.slice(0, line.length - prefix.length);
  const start = cursor - prefix.length;
  const suffix = source.slice(end).match(/^[\w.-]*/)[0];

  const instrument = lead.match(/\b(synth|kit)\s+([:']?)$/);
  let kind;
  let marker;
  if (instrument && !literalAtCursor(lead.slice(0, instrument.index))) {
    kind = instrument[1] === "kit" ? "kit" : "preset";
    marker = instrument[2];
  } else if (literal?.character === '"') {
    return miniContext(source, cursor, end, line, { index: literal.index - startOfLine });
  } else if (literal) return null;
  else if (/^\s*use\s+$/.test(lead)) kind = "package";
  else if (/^\s*voice\s+\w+\s+on\s+$/.test(lead)) kind = "bus";
  else if (/\|>\s*$/.test(lead)) kind = "transform";
  else if (/[=(,\[]\s*$/.test(lead) && !/^\s*(?:effect|signature)\b/.test(lead)) kind = "expression";
  else kind = "syntax";
  const automatic = /[(,=\[:]$|\|>$/.test(lead.trimEnd())
    || /^\s*(?:fx|send)\s+\w+\s*:\s*\w+\s+$/.test(lead);
  return { kind, prefix, source, cursor, start, end: end + suffix.length, marker, automatic };
}

function miniItems({ prefix, depth, afterAtom }) {
  const steps = [
    ["^1", "Use the first degree relative to this score's root and pitch frame."],
    ["^2", "Use the second degree of the active pitch frame."],
    ["^3", "Use the third degree of the active pitch frame."],
    ["~", "Leave a silent step with the same duration as a note."],
    ["[~ ~]", "Subdivide one step into two positions you can fill independently.", 4],
    ["?d", "Leave a degree hole for a realization to fill."],
    ["?", "Leave a note hole for a realization to fill."],
  ];
  if (depth > 0) steps.push(["]", "Close this group of subdivided steps."]);
  if (afterAtom) steps.push(
    ["*2", "Repeat the preceding note or group twice."],
    ["/2", "Slow this note or group by a factor of two."],
    ["@2", "Give the preceding event or group twice its usual weight."],
  );
  return steps.filter(([name]) => name.startsWith(prefix))
    .map(([insert, summary, caretBack]) => ({ insert, summary, caretBack, kind: "Pattern" }));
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
  let active = 0;
  let entries = [];
  let position;
  let hint;
  let sequence = 0;
  let escapePosition;
  let timer;

  function dismiss() {
    clearTimeout(timer);
    sequence += 1;
    entries = [];
    menu.hidden = true;
    editor.removeAttribute("aria-activedescendant");
  }

  function valid(context) {
    return editor.value === context.source && editor.selectionStart === context.cursor
      && editor.selectionEnd === context.selectionEnd;
  }

  function currentContext() {
    const end = editor.selectionEnd;
    const context = cursorContext(editor.value, editor.selectionStart, end);
    return context && { ...context, selectionEnd: end };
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
    appendHint();
    announcement.textContent = `${index + 1} of ${entries.length}. ${name.textContent}. ${chosen.summary}`;
    place();
  }

  function appendHint() {
    if (!hint) return;
    const paragraph = document.createElement("p");
    paragraph.className = "argument-hint";
    paragraph.textContent = hint;
    details.append(paragraph);
  }

  function accept(index = active) {
    if (!entries[index] || !valid(position)) return dismiss();
    const entry = entries[index];
    const context = position;
    const before = editor.value;
    let inserted = entry.insert;
    let replacementStart = context.start;
    const following = before.slice(context.end);
    if ((entry.kind === "Syntax" || entry.kind === "Directive") && /^[a-zA-Z@][\w@-]*$/.test(inserted)
        && !/^[\s(),;\[\]{}]/.test(following)) inserted += " ";
    if (entry.kind === "Argument value" && before[context.start - 1] === ":") {
      if (inserted.startsWith(":")) inserted = inserted.slice(1);
      else if (inserted.startsWith("'")) replacementStart -= 1;
    } else if ((context.marker === ":" || context.marker === "") && /^\d/.test(inserted)) {
      replacementStart -= Number(context.marker === ":");
      inserted = "'" + inserted + "'";
    } else if (context.marker === "") inserted = ":" + inserted;
    else if (context.marker === "'" && !following.startsWith("'")) inserted += "'";
    if (entry.caretBack === 1 && inserted.endsWith("()") && following.startsWith("(")) inserted = inserted.slice(0, -2);
    editor.setRangeText(inserted, replacementStart, context.end, "end");
    let caret = editor.selectionStart - (inserted === entry.insert ? (entry.caretBack ?? 0) : 0);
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
    if (entry.kind === "Named argument" || (entry.caretBack === 1 && inserted.endsWith("()"))) {
      timer = setTimeout(() => request(true), 120);
    }
  }

  function render(context, options, force, argumentHint) {
    if (!valid(context)) return;
    const previouslySelected = position?.source === context.source && position.cursor === context.cursor
      ? entries[active]?.insert : undefined;
    position = context;
    hint = argumentHint;
    const seen = new Set();
    entries = options.filter(entry => {
      const spelling = entry.name ?? entry.insert;
      if (seen.has(spelling) || (!force && entry.insert === context.prefix)) return false;
      seen.add(spelling);
      return true;
    });
    const hintOnly = entries.length === 0;
    list.hidden = hintOnly;
    menu.classList.toggle("hint-only", hintOnly);
    if (hintOnly) {
      menu.hidden = !hint;
      editor.removeAttribute("aria-activedescendant");
      details.replaceChildren();
      appendHint();
      if (hint) {
        if (force) announcement.textContent = hint;
        place();
      } else if (force) announcement.textContent = "No suggestions at this position.";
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
    const context = currentContext();
    if (!context || (!force && !context.prefix && !context.automatic)) {
      dismiss();
      if (force) announcement.textContent = "No suggestions at this position.";
      return;
    }
    if (context.kind === "mini") {
      render(context, miniItems(context), force);
      return;
    }
    try {
      const utf8 = new TextEncoder();
      const reply = await query({
        operation: "complete",
        source: context.source,
        prefix: context.prefix,
        cursor: utf8.encode(context.source.slice(0, context.cursor)).length,
        start: utf8.encode(context.source.slice(0, context.start)).length,
        end: utf8.encode(context.source.slice(0, context.end)).length,
        context: context.kind,
      });
      if (id === sequence && document.activeElement === editor) render(context, reply.items, force, reply.hint);
    } catch {
      if (id === sequence && force) announcement.textContent = "Suggestions are unavailable.";
    }
  }

  editor.addEventListener("input", () => {
    escapePosition = undefined;
    dismiss();
    timer = setTimeout(() => request(), 120);
  });
  editor.addEventListener("keydown", event => {
    if (event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
    if (menu.hidden) {
      if (event.key !== "Tab" || event.shiftKey || escapePosition && valid(escapePosition)) return;
      const context = currentContext();
      if (!context) return;
      event.preventDefault();
      escapePosition = context;
      clearTimeout(timer);
      request(true);
      return;
    }
    if (entries.length && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      select(Math.max(0, Math.min(entries.length - 1, active + (event.key === "ArrowDown" ? 1 : -1))));
    } else if (entries.length && ((event.key === "Tab" && !event.shiftKey) || event.key === "Enter")) {
      event.preventDefault();
      event.stopPropagation();
      accept();
    } else if (event.key === "Escape") {
      escapePosition = position;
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
