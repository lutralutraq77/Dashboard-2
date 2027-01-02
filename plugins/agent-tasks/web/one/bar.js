// The box to type in. What is typed and attached stays with its agent until it is sent. Behind the
// plus: files, what goes with a message, and the person's own buttons. Beside it: the AI.

import { h, icon, toast } from "/dom.js";
import { openMenu } from "/menu.js";
import { dropAll, join, onlyFiles, uploadAll } from "../files.js";
import { patch } from "../patch.js";
import { draw, here, home, onLeave, send as toServer, state, tell as tellServer } from "../store.js";
import { LEVELS, isLocal, localId, localName, modelChoices, sentWith } from "../words.js";
import { boxId, inBox } from "../together.js";
import { ask as toBox, boxes, tell as tellBox } from "./boxes.js";
import { isQuiet, levelOf, modelOf } from "./box-words.js";
import { isPicture, readyFor } from "./pictures.js";
import { current, pick } from "./screen.js";

/** How high the box may grow. */
const HIGHEST = 180;
const EMPTY = { text: "", files: [], research: false };

/** `edit()` opens the window for the person's own buttons. */
export function makeBar({ edit }) {
  /** What was typed and attached, by the id of its agent. */
  const drafts = new Map();
  let place = "";
  let files = [];
  let research = false;
  let sending = false;
  /** Pictures that are being made smaller. A message waits for them. */
  let adding = 0;
  let shown = null;
  /** For each picture, its address in the page. */
  const pictures = new Map();

  const box = h("textarea", { id: "say", rows: "1", autocomplete: "off", "aria-label": "Message", oninput: () => (grow(), update()), onkeydown: keys, onpaste: pasted });
  const plus = h("button", { type: "button", class: "button small square", "aria-label": "Files, your buttons and more", "aria-haspopup": "menu", onclick: () => plusMenu() }, icon("plus"));
  const tags = h("div", { class: "row wraps" });
  const model = h("button", { type: "button", class: "button small model", "aria-haspopup": "menu", onclick: () => modelMenu() });
  const go = h("button", { type: "button", class: "go", "aria-label": "Send", onclick: () => send() });
  const choose = h("input", { type: "file", multiple: true, class: "unseen", tabindex: "-1", "aria-hidden": "true", onchange: () => (add([...choose.files]), (choose.value = "")) });
  const attached = h("ul", { class: "attached", "aria-label": "Attached files" });
  const el = h("form", { class: "bar", onsubmit: (event) => event.preventDefault(), ondragover: over, ondragleave: () => el.classList.remove("drop"), ondrop: dropped }, attached, box, choose, h("div", { class: "row" }, plus, tags, h("span", { class: "gap" }), model, go));

  function grow() {
    box.style.setProperty("height", "0");
    box.style.setProperty("height", `${Math.min(HIGHEST, Math.max(46, box.scrollHeight))}px`);
  }

  // Files

  async function add(more) {
    if (!more.length || sending) return;
    const its = place;
    adding++;
    update();
    const light = await readyFor(Boolean(inBox(its)), more);
    adding--;
    const { list, says } = join(its === place ? files : (drafts.get(its)?.files ?? []), light);
    if (says) toast(says);
    if (its === place) files = list;
    else drafts.set(its, { ...EMPTY, ...drafts.get(its), files: list });
    draw();
    if (its === place) box.focus();
  }

  function pasted(event) {
    const found = [...(event.clipboardData?.files ?? [])];
    // A copied piece of a table or document comes as text and as a picture of it. The text counts
    if (!found.length || event.clipboardData.types.includes("text/plain")) return;
    event.preventDefault();
    add(found);
  }

  function over(event) {
    if (!event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    el.classList.add("drop");
  }

  function dropped(event) {
    el.classList.remove("drop");
    if (!event.dataTransfer?.files.length) return;
    event.preventDefault();
    add([...event.dataTransfer.files]);
  }

  function showFiles() {
    if (shown?.[0] === files && shown[1] === sending) return;
    shown = [files, sending];
    for (const [file, url] of pictures) {
      if (files.includes(file)) continue;
      URL.revokeObjectURL(url);
      pictures.delete(file);
    }
    const picture = (file) => {
      if (!isPicture(file)) return icon("file");
      if (!pictures.has(file)) pictures.set(file, URL.createObjectURL(file));
      return h("img", { src: pictures.get(file), alt: "" });
    };
    const remove = (at) => {
      files = files.filter((_, n) => n !== at);
      draw();
      box.focus();
    };
    attached.replaceChildren(...files.map((file, at) => h("li", {}, picture(file), h("span", { title: file.name }, file.name), h("button", { type: "button", class: "quiet", "aria-label": `Remove ${file.name}`, disabled: sending, onclick: () => remove(at) }, icon("close")))));
    attached.hidden = !files.length;
  }

  // Menus

  function plusMenu() {
    const { project, n } = current();
    const turn = (name, on, run, about, more = {}) => ({ name, about, on, run, ...more });
    const flip = (name) => () => tellBox({ do: "choose", id: project.id, [name]: !project.with[name] });
    const own = here().buttons.filter((one) => one.text.trim());
    openMenu(
      plus,
      [
        { name: "Add files", about: "Or paste them, or drop them here", icon: "file", run: () => choose.click() },
        ...(project && n === null
          ? [
              turn("Plan first", project.plan, () => tellBox({ do: "choose", id: project.id, plan: !project.plan }), "Nothing changes before your yes"),
              { name: "Skills", about: "What the agent knows how to do", icon: "bolt", run: skillMenu },
              turn("Research", research, () => ((research = !research), update(), box.focus()), project.with.search ? "A report from many searches" : "It needs web search", { disabled: !project.with.search }),
              turn("Web search", project.with.search, flip("search")),
              turn("Memory", project.with.memory, flip("memory"), "Notes about this project"),
            ]
          : []),
        null,
        ...own.map((one) => ({ name: one.name, icon: "right", run: () => send(one.text) })),
        ...(here() === home ? [{ name: own.length ? "Edit your buttons" : "Make your own buttons", icon: "pen", run: edit }] : []),
      ],
      { name: "Add to the message", wide: true },
    );
  }

  function skillMenu() {
    const all = boxes.skills.get(current().project.id) ?? [];
    if (!all.length) return toast("The agent says what it knows when a chat starts here.");
    const take = (name) => {
      box.value = `/${name} ${box.value}`;
      grow();
      update();
      box.focus();
      box.setSelectionRange(box.value.length, box.value.length);
    };
    openMenu(plus, all.map(({ name, about, own }) => ({ name: `/${name}`, about: own ? `${about} (yours)` : about, run: () => take(name) })), { name: "Skills", wide: true });
  }

  function modelMenu() {
    const now = current();
    openMenu(model, now.agent ? serverModels(now.agent) : boxModels(now.project), { name: "AI and effort", wide: true });
  }

  function serverModels({ id, with: its }) {
    const side = here();
    const [claude, locals] = modelChoices(side, its.model);
    const change = (more) => tellServer({ do: "choose", id, ...more });
    const one = (about) => ([model, name, disabled]) => ({ name, about, on: its.model === model, disabled, run: () => change({ model, ...(isLocal(model) ? {} : { effort: side.models.find((other) => other.id === model)?.usual }) }) });
    const local = isLocal(its.model);
    const thinks = side.locals.find((other) => localId(other.name) === its.model)?.think;
    return [
      ...claude.list.map(one(side.key ? "Claude Code" : "Needs your Claude plan or an API key")),
      ...(locals.list.length ? [null, ...locals.list.map(one("On your own network"))] : []),
      ...(local && !thinks ? [] : [null]),
      ...(local ? (thinks ? [{ name: "Thinking", about: "Slower", on: its.thinking, run: () => change({ thinking: !its.thinking }) }] : []) : side.efforts.map((effort) => ({ name: `${LEVELS[effort] ?? effort} effort`, on: its.effort === effort, run: () => change({ effort }) }))),
    ];
  }

  function boxModels({ id, with: its }) {
    const { models } = boxes.server;
    const chosen = modelOf(models, its.model);
    const change = (more) => tellBox({ do: "choose", id, ...more });
    return [
      ...(models.usual ? [] : [{ name: "Claude Code's default", on: !its.model, run: () => change({ model: "" }) }]),
      ...models.list.map(({ id: model, name, about }) => ({ name, about: [model === models.usual && "Default", about].filter(Boolean).join(". "), on: chosen?.id === model, run: () => change({ model }) })),
      null,
      ...["", ...(chosen?.efforts ?? ["low", "medium", "high", "xhigh", "max"])].map((effort) => ({ name: `${levelOf(effort)} effort`, on: its.effort === effort, run: () => change({ effort }) })),
      null,
      { name: "Thinking", about: "Show in short what it thinks", on: its.thinking, run: () => change({ thinking: !its.thinking }) },
    ];
  }

  // Sending

  function keys(event) {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (!go.disabled) send();
  }

  /** What a message to a box is sent as, or why it can't be sent now. */
  function boxRequest(project, n) {
    const { id, title, name, state: now, goes_on: goesOn } = project;
    if (n === null) return { do: !isQuiet(project) ? "say" : goesOn ? "goon" : "start", id };
    if (!isQuiet(project) && now !== "open") return void toast(`“${title || name}” is working in ${name} now. Two would change the same files.`);
    return { do: "goon", id, chat: n, over: true };
  }

  async function send(words) {
    const now = current();
    const own = typeof words === "string";
    const text = (own ? words : box.value).trim();
    const sent = own ? [] : files;
    if (sending || adding || (!text && !sent.length)) return;
    const { agent, project, n } = now;
    const request = agent ? { do: "send", id: agent.id } : boxRequest(project, n);
    if (!request) return;
    const its = place;
    const server = here().id;
    const ask = agent ? (one) => toServer(one, server) : toBox;
    const looks = research && !own;
    sending = true;
    update();
    // The files first. The person may go to another agent meanwhile
    const names = await uploadAll(ask, sent).catch((error) => void toast([error.message, error.hint].filter(Boolean).join(" ")));
    const all = names && { ...request, text: text || (agent ? onlyFiles(sent.length) : ""), files: names, ...(project && { research: looks }) };
    const done = all && (await (agent ? tellServer(all) : tellBox(all)));
    if (names && !done) dropAll(ask, names);
    sending = false;
    if (done && !own) {
      if (place === its) fill(EMPTY);
      else drafts.delete(its);
    }
    if (place === its) state.toEnd = true;
    // An earlier chat that goes on is the one that is there now
    if (done && project && n !== null && place === its) pick(boxId(project.id));
    draw();
  }

  function fill(draft) {
    box.value = draft.text;
    ({ files, research } = draft);
    grow();
  }

  function keep(next) {
    if (place === next) return;
    if (box.value.trim() || files.length || research) drafts.set(place, { text: box.value, files, research });
    else drafts.delete(place);
    fill(drafts.get(next) ?? EMPTY);
    place = next;
  }

  function update() {
    const now = current();
    if (!now) return;
    const { agent, project, n } = now;
    keep(now.item.id);
    // Research is made of searches
    research &&= Boolean(project?.with.search);
    const busy = project && ["starting", "ending"].includes(project.state) && n === null;
    const live = agent ? agent.live : n === null && !isQuiet(project) && project.state !== "open";
    box.placeholder = live ? "Add a message. It waits its turn" : n !== null && project ? "Write here to go on with this chat" : "Message";
    box.readOnly = sending;
    const on = [project?.plan && n === null && ["Plan first", "plan-off"], research && ["Research", "research-off"]].filter(Boolean);
    patch(tags, on.map(([words, what]) => h("button", { type: "button", class: "button small looking", "data-key": what, "data-do": what, "aria-label": `${words} is on. Switch it off` }, words, icon("close"))));
    model.textContent = agent ? sentWith(agent.with, here().models, here().locals, here().older) : boxSays(project);
    model.title = agent && isLocal(agent.with.model) ? localName(agent.with.model) : "";
    plus.disabled = sending;
    go.disabled = sending || adding > 0 || Boolean(busy) || (!box.value.trim() && !files.length);
    showFiles();
  }

  function boxSays({ with: { model: id, effort } }) {
    const name = modelOf(boxes.server.models, id)?.name ?? (id || "Claude Code");
    return effort ? `${name}, ${levelOf(effort).toLowerCase()} effort` : name;
  }

  onLeave(
    () => box.blur(),
    () => Boolean(box.value.trim() || files.length) || document.activeElement === box,
  );

  return {
    el,
    update,
    focus: () => box.focus(),
    actions: {
      "plan-off": () => tellBox({ do: "choose", id: current().project.id, plan: false }),
      "research-off": () => ((research = false), update(), box.focus()),
    },
  };
}
