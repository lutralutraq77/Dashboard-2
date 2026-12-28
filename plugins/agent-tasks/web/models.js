// The window for local models: which there are, how much each can remember, and adding one.

import { h, openDialog } from "/dom.js";
import { dashboard } from "/kit.js";
import { patch } from "./patch.js";
import { button } from "./side.js";
import { state, tellForm } from "./store.js";
import { field, input, keep } from "./windows.js";
import { fitSays } from "./words.js";

/** Where the programs that run local models usually listen. */
const RUNNERS = { Ollama: "http://localhost:11434", "LM Studio": "http://localhost:1234", "llama.cpp": "http://localhost:8080", Other: "" };
/** After the last key, before a size is looked at. */
const PAUSE = 250;

export function models() {
  const list = h("div", { class: "have" });
  const says = h("p", { class: "bad", role: "status" });
  const via = h("select", { id: "via" }, Object.keys(RUNNERS).map((name) => h("option", {}, name)));
  const name = input("name", { maxlength: "100", placeholder: "qwen3:8b" });
  const url = input("url", { inputmode: "url", value: RUNNERS.Ollama });
  const think = h("input", { type: "checkbox", id: "think" });
  const memory = input("memory", { maxlength: "12", placeholder: "32k" });
  const fits = h("small", { class: "muted", role: "status" });
  const about = () => ({ name: name.value.trim(), via: via.value, url: url.value.trim() });

  let timer;
  let turn = 0;
  const show = (words, bad = false) => {
    turn += 1;
    fits.className = bad ? "bad" : "muted";
    fits.textContent = words;
  };
  const showFit = async () => {
    const typed = memory.value.trim();
    const more = "Leave it empty to ask the server when the model is added.";
    if (!typed) return show(`Also called context size. ${more}`);
    const now = ++turn;
    const answer = await dashboard.ask({ get: "fit", memory: typed }).catch(() => null);
    if (now !== turn) return;
    show(answer ? fitSays(answer.fit, via.value) : "Write a number, such as 32768 or 32k.", !answer || answer.fit.small);
  };
  const askServer = async () => {
    show("Asking the server.");
    const answer = await tellForm({ do: "model-ask", ...about() }, (words) => show(words, true));
    if (!answer) return;
    memory.value = inField(answer);
    show(fitSays(answer.fit, via.value), answer.fit.small);
  };
  memory.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(showFit, PAUSE);
  });
  via.addEventListener("change", () => {
    if (!url.value.trim() || Object.values(RUNNERS).includes(url.value.trim())) url.value = RUNNERS[via.value];
    showFit();
  });
  const add = async (event) => {
    event.preventDefault();
    says.textContent = "";
    const request = { do: "model-add", ...about(), think: think.checked, memory: memory.value.trim() || undefined };
    if (!(await tellForm(request, (words) => (says.textContent = words)))) return;
    name.value = memory.value = "";
    showFit();
  };
  const { dialog } = openDialog("Local models", () => [
    h("p", { class: "muted" }, "Models that run on this server or on your own network. They work with servers that understand Anthropic's messages, such as Ollama, LM Studio and llama.cpp."),
    list,
    h(
      "form",
      { class: "fields", onsubmit: add },
      field("Runs with", via),
      field("Model name", name, "As that program calls it."),
      field("Address", url, "localhost is the server that runs this dashboard."),
      h("div", { class: "field" }, h("label", { for: "memory" }, "Memory size, in tokens"), h("div", { class: "row" }, memory, h("button", { type: "button", class: "button", onclick: askServer }, "Ask the server")), fits),
      h("label", { class: "check" }, think, "This model can think"),
      says,
      h("footer", {}, h("button", { class: "button main" }, "Try and add")),
    ),
  ]);
  showFit();

  // Each model that is there has a field for its size, which stays while the list is drawn again
  const sizes = new Map();
  const saveSize = async (event) => {
    const { name } = event.target.dataset;
    const model = state.locals.find((one) => one.name === name);
    const typed = event.target.value.trim();
    const problem = (words) => (sizes.set(name, words), redraw());
    sizes.delete(name);
    if (!typed) event.target.value = inField(model);
    else await tellForm({ do: "model-memory", name, memory: typed }, problem);
    redraw();
  };
  const line = (model, i) => {
    const words = sizes.get(model.name) ?? fitSays(model.fit, model.via);
    return h(
      "div",
      { class: "row line", "data-key": model.name },
      h("div", { class: "wide-text" }, h("b", {}, model.name), h("small", {}, `${model.via}, ${model.url}${model.think ? "" : ", cannot think"}`), h("small", { class: sizes.has(model.name) || model.fit?.small ? "bad" : "", role: "status" }, words)),
      h("input", { class: "input size", id: `size-${i}`, "data-name": model.name, maxlength: "12", autocomplete: "off", placeholder: "Size", "aria-label": `Memory size of ${model.name}, in tokens`, value: inField(model) }),
      button("Remove", "model-remove", { "data-name": model.name, "aria-label": `Remove ${model.name}` }),
    );
  };
  const redraw = () =>
    patch(
      list,
      state.locals_problem && h("p", { class: "message" }, state.locals_problem),
      state.locals.map(line),
      Object.entries(state.tries).map(([name, problem]) => h("p", { class: problem ? "message" : "muted", "data-key": `try-${name}` }, problem || `Trying ${name}. It has to read a file, which can take a few minutes the first time.`)),
    );
  list.addEventListener("change", saveSize);
  keep(dialog, redraw);
}

/** The size as it stands in a field: short when that says the same. */
const inField = ({ memory }) => (!memory ? "" : memory % 1000 ? String(memory) : `${memory / 1000}k`);
