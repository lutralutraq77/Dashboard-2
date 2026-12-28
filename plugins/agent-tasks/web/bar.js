// The box to type in: a message, an answer to the open question, or the task of a new agent.
// The text has a line of its own. Everything that goes with it is in the row below.

import { h } from "/dom.js";
import { rings } from "./account.js";
import { patch } from "./patch.js";
import { act, chosen, draw, here, home, loadChat, onLeave, state, tell } from "./store.js";
import { optionsOf } from "./pick.js";
import { LEVELS, firstNeed, isLocal, localName, modelChoices, readsLikeQuestion } from "./words.js";

const HIGHEST = 180;

/** `begin(task)` starts a new agent and tells if that worked. `models()` opens the list of local models. */
export function makeBar({ begin, models }) {
  /** What the person said the text is, until it is sent: "ask" or "answer". */
  let pinned = null;
  let question = "";
  let sending = false;
  /** What was typed for agents that disappeared, for when they come back. */
  const kept = new Map();

  const box = h("textarea", { id: "say", rows: "1", autocomplete: "off", oninput: () => (grow(), update()), onkeydown: keys });
  const label = h("label", { for: "say", class: "unseen" });
  const fresh = h("button", { type: "button", class: "button small", onclick: () => ((state.view = state.view === "new" ? "now" : "new"), draw(), box.focus()) });
  const kind = h("select", { "aria-label": "Send as", onchange: () => ((pinned = kind.value), update(), box.focus()) }, h("option", { value: "answer" }, "Send as answer"), h("option", { value: "ask" }, "Send as message"));
  const model = h("select", { "aria-label": "Model", onchange: chooseModel });
  const how = h("select", { onchange: chooseHow });
  const queue = h("button", { type: "button", class: "button small", onclick: send }, "Add to queue");
  const go = h("button", { type: "button", class: "go", onclick: () => (go.dataset.stops ? act("stop") : send()) });
  const plan = h("div", { class: "plan-rings" });
  const el = h("form", { class: "bar", onsubmit: (event) => event.preventDefault() }, label, box, h("div", { class: "row" }, fresh, plan, h("span", { class: "gap" }), kind, model, how, queue, go));

  const mode = () => {
    if (state.view === "new") return "new";
    const agent = chosen();
    const need = agent && firstNeed(agent);
    if (!need?.question) return "ask";
    return pinned ?? (readsLikeQuestion(box.value) ? "ask" : "answer");
  };

  /** What the next message is sent with. */
  const choice = () => (state.view === "new" ? state.fresh.with : chosen()?.with);

  function grow() {
    box.style.setProperty("height", "0");
    box.style.setProperty("height", `${Math.min(HIGHEST, box.scrollHeight)}px`);
  }

  function keys(event) {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    send();
  }

  async function send() {
    const text = box.value.trim();
    if (!text || sending) return;
    const now = mode();
    sending = true;
    update();
    const agent = chosen();
    let sent;
    if (now === "new") sent = await begin(text);
    else if (now === "answer") {
      const { ask, index } = firstNeed(agent);
      sent = await act("answer", { ask: ask.id, question: index, text });
    } else {
      sent = await act("send", { text });
      if (sent) Object.assign(state, { view: "chat", file: null });
      if (sent && !state.chat) loadChat();
    }
    sending = false;
    if (sent) {
      box.value = "";
      pinned = null;
      grow();
    }
    draw();
  }

  async function change(more) {
    if (state.view === "new") Object.assign(state.fresh.with, more);
    else await tell({ do: "choose", id: state.selected, ...more });
    draw();
  }

  function chooseModel() {
    const id = model.value;
    if (id === "+") {
      update();
      models();
    } else change({ model: id, ...(isLocal(id) || state.view !== "new" ? {} : { effort: here().models.find((one) => one.id === id)?.usual }) });
  }

  function chooseHow() {
    change(isLocal(choice().model) ? { thinking: how.value === "on" } : { effort: how.value });
  }

  function options(select, wanted, value) {
    const now = JSON.stringify(wanted);
    if (select.dataset.has !== now) {
      select.dataset.has = now;
      select.replaceChildren(...optionsOf(wanted));
    }
    select.value = value;
  }

  function leave(id) {
    // The task for a new agent has nothing to do with it
    if (state.view === "new") return;
    if (box.value.trim()) {
      kept.set(id, box.value);
      box.value = "";
      grow();
    }
    // What someone goes on typing must not land with another agent
    box.blur();
  }

  function update() {
    const agent = chosen();
    if (!box.value && state.view !== "new" && kept.has(agent?.id)) {
      box.value = kept.get(agent.id);
      kept.delete(agent.id);
      grow();
    }
    const now = mode();
    const need = agent && firstNeed(agent);
    const asks = state.view !== "new" && Boolean(need?.question);
    // A question that arrives while someone types does not turn their words into its answer
    const id = asks ? need.ask.id : "";
    if (id !== question) {
      question = id;
      pinned = id && box.value.trim() ? "ask" : null;
      return update();
    }
    const words = { new: ["Task for a new agent", "What should the new agent do?"], answer: ["Your answer to the agent", "Type your answer, or ask about the question"], ask: ["Message to the agent", "Ask or tell the agent something"] }[now];
    label.textContent = words[0];
    box.placeholder = now === "ask" && state.view === "compare" ? `Ask or tell try ${agent.attempt?.letter} something` : words[1];
    fresh.textContent = state.view === "new" ? "Cancel new agent" : "New agent";
    fresh.setAttribute("aria-pressed", String(state.view === "new"));
    fresh.hidden = !state.agents.length;
    kind.hidden = !asks;
    kind.value = now;

    const sentWith = choice();
    // Each try of a task has its own model, in the form
    model.hidden = how.hidden = now === "answer" || !sentWith || (now === "new" && state.fresh.ways > 1);
    if (sentWith) {
      const local = isLocal(sentWith.model);
      const side = here();
      const mine = side.locals.find((one) => one.name === localName(sentWith.model));
      const [claude, locals] = modelChoices(side, sentWith.model);
      // Models are added on their own server
      if (side === home) locals.list.push(["+", side.locals.length ? "Add or remove…" : "Add a local model…"]);
      options(model, [claude, locals], sentWith.model);
      how.setAttribute("aria-label", local ? "Thinking" : "Effort");
      if (local) {
        how.hidden ||= !mine?.think;
        options(how, [["on", "Thinking on"], ["off", "Thinking off"]], sentWith.thinking ? "on" : "off");
      } else options(how, side.efforts.map((level) => [level, `${LEVELS[level] ?? level} effort`]), sentWith.effort);
    }

    patch(plan, rings(here(), model.hidden ? "" : sentWith.model));
    const text = Boolean(box.value.trim());
    const stops = now !== "new" && Boolean(agent?.live) && (now === "ask" || !text);
    go.classList.toggle("stop", stops);
    if (stops) go.dataset.stops = "yes";
    else delete go.dataset.stops;
    go.disabled = sending || (stops ? agent.stopping : !text || (now === "new" && !state.fresh.folder.trim()));
    go.setAttribute("aria-label", stops ? "Stop" : { new: "Start the agent", answer: "Send your answer", ask: "Send" }[now]);
    queue.hidden = !stops || !text;
    el.hidden = !state.loaded || (state.view !== "new" && !agent);
  }

  onLeave(leave, () => Boolean(box.value.trim()) || document.activeElement === box);

  return {
    el,
    update,
    /** Puts words in the box for the person to finish. */
    write(words) {
      box.value = words;
      pinned = "ask";
      grow();
      update();
      box.focus();
      box.setSelectionRange(words.length, words.length);
    },
    focus: () => box.focus(),
  };
}
