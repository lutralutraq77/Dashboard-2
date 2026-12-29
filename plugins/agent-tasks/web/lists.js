// The windows for roles and for own buttons, two lists that are changed in the same way, and the
// one for the pinned note.

import { h, openDialog } from "/dom.js";
import { patch } from "./patch.js";
import { optionsOf } from "./pick.js";
import { chosen, draw, home, tell, tellForm } from "./store.js";
import { field, input, keep } from "./windows.js";
import { LEVELS, RIGHTS, claudeName, freeName, isLocal, localName, modelChoices } from "./words.js";

const area = (name, value, rows, maxlength) => h("textarea", { id: name, name, class: "input", rows, maxlength }, value);
const choose = (name, value, groups) => {
  const el = h("select", { id: name, name }, optionsOf(groups));
  el.value = value;
  return el;
};
const nameOf = (model) => (isLocal(model) ? localName(model) : claudeName(model, home.models, home.older));

const ROLES = {
  title: "Roles",
  about: "A role is a set of instructions and limits that a new agent starts with. A change counts for new agents, not for ones that already work.",
  one: "role",
  list: () => home.roles,
  problem: () => home.roles_problem,
  line: (role) => nameOf(role.model),
  form: (role) => [
    field("Name", input("name", { name: "name", maxlength: "40", value: role.name })),
    field("Instructions", area("text", role.text, "6", "4000")),
    h(
      "div",
      { class: "halves" },
      field("Model", choose("model", role.model, modelChoices(home, role.model))),
      field("Effort", choose("effort", role.effort, home.efforts.map((level) => [level, LEVELS[level] ?? level]))),
      field("Spending limit in dollars", input("limit", { name: "limit", inputmode: "decimal", maxlength: "7", value: role.limit })),
      field("Minutes for one message", input("minutes", { name: "minutes", inputmode: "numeric", maxlength: "4", value: role.minutes })),
      field("What it may do", choose("rights", role.rights ?? "", [["", "Not set by the role"], ...Object.entries(RIGHTS).map(([id, [name]]) => [id, name])])),
    ),
  ],
};

const BUTTONS = {
  title: "Your buttons",
  about: "A button sends a message you often need. The buttons are above the text box, for every agent.",
  one: "button",
  list: () => home.buttons,
  problem: () => home.buttons_problem,
  line: (one) => (one.auto ? "Also sent by itself" : "Sent when you press it"),
  form: (one) => [
    field("Name on the button", input("name", { name: "name", maxlength: "30", value: one.name })),
    field("Message it sends", area("text", one.text, "4", "1000")),
    h("label", { class: "check" }, h("input", { type: "checkbox", name: "auto", checked: one.auto }), "Also send it by itself when an agent finishes and has changed files"),
    h("p", { class: "muted" }, "It is sent once for each finished job, and not again until files change."),
  ],
};

export const roles = (name = "") => change(ROLES, name);
export const buttons = () => change(BUTTONS, "");

/** Opens the window for a list, with the entry called `name` or else the first. */
function change(kind, name) {
  const side = h("div", { class: "found" });
  const form = h("form", { class: "fields", onsubmit: (event) => event.preventDefault() });
  const says = h("p", { class: "bad", role: "status" });
  const foot = h("footer", {});
  const press = (words, onclick, more = "") => h("button", { type: "button", class: `button ${more}`, onclick }, words);
  const known = (name) => kind.list().find((one) => one.name === name);

  /** The entry on screen. Its name changes with it, so a change that is on its way finds it. */
  let shown = null;
  let sending = Promise.resolve();

  const show = (entry) => {
    shown = entry ? { name: entry.name } : null;
    says.textContent = "";
    form.replaceChildren(...(entry ? kind.form(entry).flat() : [h("p", { class: "muted" }, `There is no ${kind.one} yet.`)]));
    askDelete(false);
    redraw();
  };
  const askDelete = (sure) => {
    const words = `Delete this ${kind.one}`;
    if (!shown) foot.replaceChildren();
    else if (sure) foot.replaceChildren(h("span", {}, `Delete "${shown.name}"?`), press("Cancel", () => askDelete(false)), press("Delete", drop, "danger"));
    else foot.replaceChildren(press(words, () => (askDelete(true), foot.querySelector("button").focus())));
  };
  /** One change after the other, so that a new name is known to the next one. */
  const send = (request) => {
    says.textContent = "";
    sending = sending.then(() => tellForm(request(), (words) => (says.textContent = words)));
    return sending;
  };
  const save = async ({ target }) => {
    const entry = shown;
    if (!entry || !target.name) return;
    const field = target.name;
    const value = target.type === "checkbox" ? target.checked : target.value.trim();
    const sent = ["limit", "minutes"].includes(field) ? Number(value.replace(/^\$/, "").replace(",", ".")) : field === "rights" ? value || null : value;
    const answer = await send(() => ({ do: `${kind.one}-save`, was: entry.name, name: entry.name, [field]: sent }));
    if (answer && field === "name") entry.name = value;
    if (answer) return;
    // Back to what is saved
    const saved = known(entry.name);
    if (!saved || shown !== entry) return;
    if (target.type === "checkbox") target.checked = saved[field];
    else target.value = saved[field] ?? "";
  };
  const add = async () => {
    const name = freeName(kind.list(), `New ${kind.one}`);
    if (!(await send(() => ({ do: `${kind.one}-save`, name })))) return;
    wanted = name;
    redraw();
  };
  const drop = async () => {
    const { name } = shown;
    if (!(await send(() => ({ do: `${kind.one}-remove`, name })))) return;
    show(kind.list().find((one) => one.name !== name));
    side.querySelector("button")?.focus();
  };

  /** An entry that was just added, until the program tells about it. */
  let wanted = "";
  const redraw = () => {
    if (wanted && known(wanted)) {
      const entry = known(wanted);
      wanted = "";
      show(entry);
      form.elements.name.focus();
      form.elements.name.select();
      return;
    }
    const row = (one) => h("button", { type: "button", class: "quiet", "data-key": one.name, "data-name": one.name, "aria-pressed": String(one.name === shown?.name) }, h("b", {}, one.name), h("small", {}, kind.line(one)));
    patch(side, kind.problem() && h("p", { class: "message" }, kind.problem()), kind.list().map(row), h("button", { type: "button", class: "button", "data-key": "+", "data-add": "yes" }, `Add a ${kind.one}`));
  };

  const { dialog } = openDialog(kind.title, () => [h("p", { class: "muted" }, kind.about), h("div", { class: "past set" }, side, h("div", {}, form, says, foot)), h("p", { class: "muted small" }, "Changes are saved as you make them.")], { wide: true });
  dialog.classList.add("tall");
  side.addEventListener("click", (event) => {
    const button = event.target.closest("button");
    if (button?.dataset.add) add();
    else if (button) show(known(button.dataset.name));
  });
  form.addEventListener("change", save);
  show(known(name) ?? kind.list()[0]);
  keep(dialog, redraw);
}

export function note() {
  const agent = chosen();
  const text = h("textarea", { id: "note", class: "input", rows: "4", maxlength: "500", "aria-label": "Pinned note", placeholder: "Such as: do not touch the database" }, agent.pin);
  openDialog("Pinned note", (close) => {
    const save = async (words) => {
      close();
      if (words !== agent.pin) await tell({ do: "pin", id: agent.id, text: words });
      draw();
    };
    const plain = (words, onclick) => h("button", { type: "button", class: "button", onclick }, words);
    return [
      h("p", {}, "The agent gets this with every message and again while it works, so it stays in mind in a long chat."),
      h("form", { class: "fields", onsubmit: (event) => (event.preventDefault(), save(text.value.trim())) }, text, h("p", { class: "muted" }, "It is a reminder, not a lock. Permissions are what stop an agent."), h("footer", {}, agent.pin && plain("Remove", () => save("")), plain("Cancel", close), h("button", { class: "button main" }, "Save"))),
    ];
  });
  text.focus();
}
