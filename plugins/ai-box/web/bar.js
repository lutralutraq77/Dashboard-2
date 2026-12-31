// The bar under the chat: the box to type in, and what goes with a message, as in Claude's own
// chat: files, skills, web search, research and memory behind the plus, and the model, its effort
// and its thinking beside the button that sends. In the shell the same box takes a command.

import { h, icon, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { dropAll, join, smaller, uploadAll } from "./files.js";
import { patch } from "./patch.js";
import { act, chosen, draw, inWords, state, tell } from "./store.js";
import { isQuiet, levelOf, modelOf, skillsLike, slashed, withSays } from "./words.js";

/** How high the box to type in may grow. */
const HIGHEST = 180;
const EMPTY = { text: "", files: [], research: false };

export function makeBar() {
  /** What was typed and attached for each project and view, until it is sent. */
  const drafts = new Map();
  let place = "";
  let files = [];
  let research = false;
  let sending = false;
  /** The menu that is open: "", "plus", "skills", "slash" or "model". */
  let open = "";
  /** The skill that Enter takes while someone types a / and a name. */
  let at = 0;
  /** Files that are being made smaller. A message waits for them. */
  let adding = 0;
  let shownFiles = null;
  /** For each picture, its address in the page. */
  const pictures = new Map();

  const box = h("textarea", { id: "say", rows: "1", autocomplete: "off", oninput: typed, onkeydown: keys, onpaste: pasted });
  const label = h("label", { for: "say", class: "unseen" });
  const plus = h("button", { type: "button", class: "button small square", "data-do": "bar-menu", "data-menu": "plus", "aria-label": "Add files, skills and more", "aria-haspopup": "menu" }, icon("plus"));
  const fresh = h("button", { type: "button", class: "button small", "data-do": "start" }, "New chat");
  const model = h("button", { type: "button", class: "button small model", "data-do": "bar-menu", "data-menu": "model", "aria-haspopup": "menu" });
  const go = h("button", { type: "button", class: "go", onclick: () => (go.dataset.stops ? act("stop") : send()) });
  const choose = h("input", { type: "file", multiple: true, class: "unseen", tabindex: "-1", "aria-hidden": "true", onchange: () => (add([...choose.files]), (choose.value = "")) });
  const attached = h("ul", { class: "attached", "aria-label": "Attached files" });
  const tag = h("button", { type: "button", class: "button small looking", "data-do": "bar-research", "aria-label": "Research is on. Switch it off" }, "Research", icon("close"));
  const planning = h("button", { type: "button", class: "button small looking", "data-do": "bar-plan", "aria-label": "Plan first is on. Switch it off" }, "Plan first", icon("close"));
  const menu = h("div", { class: "barmenu", role: "menu" });
  const el = h("form", { class: "bar", onsubmit: (event) => event.preventDefault(), ondragover: over, ondragleave: () => el.classList.remove("drop"), ondrop: dropped }, menu, label, attached, box, choose, h("div", { class: "row" }, plus, fresh, tag, planning, h("span", { class: "gap" }), model, go));

  const isShell = () => state.view === "inside";
  const skills = () => state.skills.get(state.selected) ?? [];
  const isBusy = (project) => project.state === "starting" || project.state === "ending" || sending;

  function grow() {
    box.style.setProperty("height", "0");
    box.style.setProperty("height", `${Math.min(HIGHEST, box.scrollHeight)}px`);
  }

  // Files

  async function add(more) {
    if (!more.length || sending || isShell()) return;
    const its = place;
    adding++;
    update();
    const light = await Promise.all(more.map(lighter));
    adding--;
    const before = its === place ? files : (drafts.get(its)?.files ?? []);
    const { list, says } = join(before, light);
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
    if (isShell() || !event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    el.classList.add("drop");
  }

  function dropped(event) {
    el.classList.remove("drop");
    if (isShell() || !event.dataTransfer?.files.length) return;
    event.preventDefault();
    add([...event.dataTransfer.files]);
  }

  function showFiles() {
    if (shownFiles?.[0] === files && shownFiles[1] === sending) return;
    shownFiles = [files, sending];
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
    const remove = (n) => {
      files = files.filter((_, i) => i !== n);
      draw();
      box.focus();
    };
    attached.replaceChildren(...files.map((file, n) => h("li", {}, picture(file), h("span", { title: file.name }, file.name), h("button", { type: "button", class: "quiet", "aria-label": `Remove ${file.name}`, disabled: sending, onclick: () => remove(n) }, icon("close")))));
    attached.hidden = !files.length;
  }

  // Menus

  const item = (words, what, { about, ticked, role = "menuitem", ...more } = {}) =>
    h("button", { type: "button", role, "data-key": `${what} ${more["data-name"] ?? words}`, "data-do": what, "aria-checked": ticked === undefined ? null : String(ticked), ...more }, h("span", {}, words, about && h("small", {}, about)), ticked && icon("check"));

  function plusMenu({ with: its, plan }) {
    const tick = { role: "menuitemcheckbox" };
    return [
      item("Add files or photos", "bar-files", { about: "You can also paste them, or drop them here" }),
      item("Skills", "bar-menu", { "data-menu": "skills", about: "What Claude knows how to do. Or type /" }),
      item("Research", "bar-research", { ...tick, ticked: research, disabled: !its.search, about: its.search ? "Many searches, then a report with sources" : "It needs web search" }),
      item("Plan first", "bar-plan", { ...tick, ticked: plan, about: "Claude looks around and shows a plan. It changes nothing before you say yes" }),
      item("Web search", "bar-flip", { ...tick, "data-name": "search", ticked: its.search, about: "Anthropic searches, so no site has to be open" }),
      item("Memory", "bar-flip", { ...tick, "data-name": "memory", ticked: its.memory, about: "Claude keeps notes about this project" }),
    ];
  }

  function skillMenu(project, all) {
    if (!skills().length) return [h("p", { class: "muted" }, "Claude says what it knows when a chat starts here."), isQuiet(project) && item("Start a chat", project.goes_on ? "goon" : "start")];
    if (!all.length) return [h("p", { class: "muted" }, "There is no such skill.")];
    return all.map(({ name, about, own }, n) => item(`/${name}`, "bar-skill", { "data-name": name, about: own ? `${about} (yours)` : about, "data-now": open === "slash" && n === at ? "yes" : null }));
  }

  function modelMenu({ with: its }) {
    const { models } = state.server;
    const now = modelOf(models, its.model);
    const one = (ticked, words, field, value, about) => item(words, "bar-with", { role: "menuitemradio", ticked, "data-name": `${field} ${value}`, "data-field": field, "data-value": value, about });
    const level = (value) => h("button", { type: "button", role: "menuitemradio", class: "button small", "data-key": `effort ${value}`, "data-do": "bar-with", "data-field": "effort", "data-value": value, "aria-checked": String(its.effort === value) }, levelOf(value));
    const efforts = now?.efforts ?? ["low", "medium", "high", "xhigh", "max"];
    return [
      !models.usual && one(!its.model, "Default model", "model", "", "The one that Claude Code picks"),
      models.list.map(({ id, name, about }) => one(now?.id === id, name, "model", id, [id === models.usual && "Default", about].filter(Boolean).join(". "))),
      efforts.length > 0 && h("div", { class: "levels", role: "group", "aria-label": "Effort" }, h("b", {}, "Effort"), h("small", {}, "More effort is more thorough, but slower, and uses more of your plan."), h("div", { class: "row" }, ["", ...efforts].map(level))),
      item("Thinking", "bar-flip", { role: "menuitemcheckbox", "data-name": "thinking", ticked: its.thinking, about: "Show what Claude thinks, in short" }),
    ];
  }

  function showMenu(project) {
    if (isShell() || el.hidden) open = "";
    const typedNow = slashed(box.value);
    const found = open === "slash" ? skillsLike(skills(), typedNow ?? "") : skills();
    if (open === "slash" && (typedNow === null || !found.length)) open = "";
    at = Math.min(at, Math.max(0, found.length - 1));
    const inside = { plus: () => plusMenu(project), skills: () => skillMenu(project, found), slash: () => skillMenu(project, found), model: () => modelMenu(project) }[open];
    menu.hidden = !inside;
    menu.dataset.is = open;
    menu.setAttribute("aria-label", { model: "Model and effort", plus: "Add to the message" }[open] ?? "Skills");
    patch(menu, inside?.() ?? []);
    if (open === "slash") menu.querySelector("[data-now]")?.scrollIntoView({ block: "nearest" });
    plus.setAttribute("aria-expanded", String(open === "plus" || open === "skills"));
    model.setAttribute("aria-expanded", String(open === "model"));
  }

  /** Opens a menu, or closes the one that is open. */
  function turn(which) {
    open = open === which ? "" : which;
    update();
    if (open) (menu.querySelector("[aria-checked=true]") ?? menu.querySelector("button"))?.focus();
  }

  function close(back) {
    if (!open) return false;
    const from = open === "model" ? model : plus;
    const typing = open === "slash";
    open = "";
    update();
    if (back) (typing ? box : from).focus();
    return true;
  }

  function takeSkill(name) {
    const rest = slashed(box.value) === null ? box.value.replace(/^\/\S*\s*/, "") : "";
    open = "";
    box.value = `/${name} ${rest}`;
    grow();
    update();
    box.focus();
    box.setSelectionRange(box.value.length, box.value.length);
  }

  // Typing and sending

  function typed() {
    grow();
    at = 0;
    if (!isShell() && slashed(box.value) !== null) open = "slash";
    else if (open) open = "";
    update();
  }

  function keys(event) {
    if (event.isComposing) return;
    if (open === "slash") {
      const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      const all = skillsLike(skills(), slashed(box.value) ?? "");
      if (by) {
        event.preventDefault();
        at = (at + by + all.length) % all.length;
        return update();
      }
      if (event.key === "Tab" || (event.key === "Enter" && !event.shiftKey && all[at].name !== slashed(box.value))) {
        event.preventDefault();
        return takeSkill(all[at].name);
      }
    }
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    if (!go.disabled && !go.dataset.stops) send();
  }

  async function sendCommand(id, text) {
    const all = state.shells.get(id) ?? [];
    state.shells.set(id, [...all, { command: text, text: "", code: null }]);
    const sent = await tell({ do: "shell", id, text });
    if (!sent) state.shells.set(id, all);
    return sent;
  }

  async function sendMessage(id, text) {
    // The files first. The person may go to another project meanwhile, which has its own `research`
    const looks = research;
    const names = await uploadAll(dashboard.ask, files).catch((error) => void toast(inWords(error)));
    if (!names) return null;
    const project = state.projects.find((one) => one.id === id);
    const what = !project || !isQuiet(project) ? "say" : project.goes_on ? "goon" : "start";
    const sent = await tell({ do: what, id, text, files: names, research: looks });
    if (!sent) dropAll(dashboard.ask, names);
    return sent;
  }

  async function send() {
    const text = box.value.trim();
    if (sending || adding || (!text && (isShell() || !files.length))) return;
    const its = place;
    sending = true;
    open = "";
    update();
    const sent = await (isShell() ? sendCommand : sendMessage)(state.selected, text);
    sending = false;
    state.toEnd = true;
    if (sent) {
      if (place === its) fill(EMPTY);
      else drafts.delete(its);
    }
    draw();
  }

  function fill(draft) {
    box.value = draft.text;
    ({ files, research } = draft);
    grow();
  }

  /** What was typed stays with its project, so it never lands in another one. */
  function keep(next) {
    if (place === next) return;
    drafts.set(place, { text: box.value, files, research });
    fill(drafts.get(next) ?? EMPTY);
    place = next;
    open = "";
  }

  function update() {
    const project = chosen();
    if (!project) return;
    // Research is made of searches
    research &&= project.with.search;
    const shell = isShell();
    const busy = shell ? state.shells.get(project.id)?.at(-1)?.code === null : isBusy(project);
    const something = Boolean(box.value.trim() || (!shell && files.length && !research));
    const stops = !shell && ["working", "asks", "behind"].includes(project.state) && !something;
    label.textContent = shell ? "Command" : "Message to Claude";
    box.placeholder = shell ? "Type a command" : research ? "What shall Claude look into?" : isQuiet(project) && project.goes_on ? "Write to Claude to go on with the last chat" : "Ask or tell Claude something";
    box.readOnly = !shell && sending;
    for (const one of [plus, fresh, model]) one.hidden = shell;
    tag.hidden = shell || !research;
    planning.hidden = shell || !project.plan;
    plus.disabled = sending;
    fresh.disabled = project.state === "starting";
    const says = withSays(state.server.models, project.with);
    patch(model, says, h("span", { class: "wide" }, " effort"));
    model.setAttribute("aria-label", `Model and effort: ${says} effort`);
    go.classList.toggle("stop", stops);
    if (stops) go.dataset.stops = "yes";
    else delete go.dataset.stops;
    go.disabled = busy || adding > 0 || (!stops && !something);
    go.setAttribute("aria-label", stops ? "Stop" : shell ? "Run" : "Send");
    showFiles();
    if (shell) attached.hidden = true;
    showMenu(project);
  }

  menu.addEventListener("keydown", (event) => {
    const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const all = [...menu.querySelectorAll("button")];
    all[(all.indexOf(document.activeElement) + by + all.length) % all.length]?.focus();
  });
  addEventListener("click", (event) => {
    if (open && open !== "slash" && !event.target.closest?.(".barmenu, [data-do=bar-menu]")) close(false);
  });
  addEventListener("keydown", (event) => event.key === "Escape" && !document.querySelector("dialog[open]") && close(true));

  return {
    el,
    keep,
    update,
    focus: () => box.focus(),
    /** What the buttons of the bar do, for ACTIONS in app.js. */
    actions: {
      "bar-menu": ({ menu }) => turn(menu),
      "bar-files": () => (close(false), choose.click()),
      "bar-skill": ({ name }) => takeSkill(name),
      "bar-research": () => ((research = !research), close(false), update(), box.focus()),
      "bar-plan": () => (close(false), act("choose", { plan: !chosen().plan }), box.focus()),
      "bar-flip": ({ name }) => act("choose", { [name]: !chosen().with[name] }),
      "bar-with": ({ field, value }) => act("choose", { [field]: value }),
    },
  };
}

const isPicture = (file) => /^image\/(png|jpeg|gif|webp)$/.test(file.type);

/** A large picture in a size that Claude can use. Anything else stays as it is. */
async function lighter(file) {
  if (!isPicture(file) || file.type === "image/gif") return file;
  try {
    const picture = await createImageBitmap(file);
    const size = smaller(picture, file.size);
    if (!size) return file;
    const canvas = h("canvas", size);
    const type = file.type === "image/png" && file.size < 5_000_000 ? "image/png" : "image/jpeg";
    const pen = canvas.getContext("2d");
    if (type === "image/jpeg") {
      // A jpeg can't be see-through, and would show those parts in black
      pen.fillStyle = "white";
      pen.fillRect(0, 0, size.width, size.height);
    }
    pen.drawImage(picture, 0, 0, size.width, size.height);
    picture.close();
    const blob = await new Promise((done) => canvas.toBlob(done, type, 0.9));
    return blob && blob.size < file.size ? new File([blob], file.name, { type }) : file;
  } catch {
    // The program says what is wrong with it
    return file;
  }
}
