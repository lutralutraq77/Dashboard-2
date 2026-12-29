// The box to type in: a message, an answer to the open question, or the task of a new agent.
// The text has a line of its own. Everything that goes with it is in the row below.

import { h, icon, toast } from "/dom.js";
import { rings } from "./account.js";
import { dropAll, join, onlyFiles, uploadAll } from "./files.js";
import { patch } from "./patch.js";
import { act, chosen, draw, here, home, loadChat, onLeave, send as request, state, tell } from "./store.js";
import { optionsOf } from "./pick.js";
import { LEVELS, firstNeed, isLocal, localName, modelChoices, readsLikeQuestion } from "./words.js";

const HIGHEST = 180;

/** `begin(task, files)` starts a new agent and tells if that worked. `models()` opens the list of local models. */
export function makeBar({ begin, models }) {
  /** What the person said the text is, until it is sent: "ask" or "answer". */
  let pinned = null;
  let question = "";
  let sending = false;
  /** The agent that disappeared while its message was on its way. */
  let gone = "";
  /** The files that go with the text. They are sent with it, so until then only the page has them. */
  let files = [];
  let shownFiles = null;
  /** For each picture among them, its address in the page. */
  const pictures = new Map();
  /** What was typed and attached for agents that disappeared, for when they come back. */
  const kept = new Map();

  const box = h("textarea", { id: "say", rows: "1", autocomplete: "off", oninput: () => (grow(), update()), onkeydown: keys, onpaste: pasted });
  const label = h("label", { for: "say", class: "unseen" });
  const fresh = h("button", { type: "button", class: "button small", onclick: () => ((state.view = state.view === "new" ? "now" : "new"), draw(), box.focus()) });
  const kind = h("select", { "aria-label": "Send as", onchange: () => ((pinned = kind.value), update(), box.focus()) }, h("option", { value: "answer" }, "Send as answer"), h("option", { value: "ask" }, "Send as message"));
  const model = h("select", { "aria-label": "Model", onchange: chooseModel });
  const how = h("select", { onchange: chooseHow });
  const queue = h("button", { type: "button", class: "button small", onclick: send }, "Add to queue");
  const go = h("button", { type: "button", class: "go", onclick: () => (go.dataset.stops ? act("stop") : send()) });
  const choose = h("input", { type: "file", multiple: true, class: "unseen", tabindex: "-1", "aria-hidden": "true", onchange: () => (add([...choose.files]), (choose.value = ""), box.focus()) });
  const clip = h("button", { type: "button", class: "button small", title: "You can also drop files here, or paste a screenshot", onclick: () => choose.click() }, "Attach files");
  const attached = h("ul", { class: "attached", "aria-label": "Attached files" });
  const plan = h("div", { class: "plan-rings" });
  const el = h("form", { class: "bar", onsubmit: (event) => event.preventDefault(), ondragover: over, ondragleave: () => el.classList.remove("drop"), ondrop: dropped }, label, attached, box, choose, h("div", { class: "row" }, fresh, clip, plan, h("span", { class: "gap" }), kind, model, how, queue, go));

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

  /** Files are for a message or a task, so with them the text is no answer. */
  function add(more) {
    if (!more.length || sending) return;
    const { list, says } = join(files, more);
    files = list;
    if (says) toast(says);
    pinned = "ask";
    draw();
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
    const now = [files, sending];
    if (shownFiles?.every((one, i) => one === now[i])) return;
    shownFiles = now;
    for (const [file, url] of pictures) {
      if (files.includes(file)) continue;
      URL.revokeObjectURL(url);
      pictures.delete(file);
    }
    const picture = (file) => {
      if (!/^image\/(png|jpeg|gif|webp)$/.test(file.type)) return icon("file");
      if (!pictures.has(file)) pictures.set(file, URL.createObjectURL(file));
      return h("img", { src: pictures.get(file), alt: "" });
    };
    const remove = (at) => {
      files = files.filter((_, i) => i !== at);
      draw();
      box.focus();
    };
    attached.replaceChildren(...files.map((file, at) => h("li", {}, picture(file), h("span", { title: file.name }, file.name), h("button", { type: "button", class: "quiet", "aria-label": `Remove ${file.name}`, disabled: sending, onclick: () => remove(at) }, icon("close")))));
    attached.hidden = !files.length;
  }

  function keys(event) {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    send();
  }

  async function send() {
    const now = mode();
    const text = box.value.trim() || (files.length && now !== "answer" ? onlyFiles(files.length) : "");
    if (!text || sending) return;
    // The person may go to another agent while the files are on their way
    const id = state.selected;
    const server = here().id;
    const ask = (one) => request(one, server);
    sending = true;
    update();
    let sent = null;
    if (now === "answer") {
      const { ask: need, index } = firstNeed(chosen());
      sent = await act("answer", { ask: need.id, question: index, text });
    } else {
      const names = await uploadAll(ask, files).catch((error) => toast([error.message, error.hint].filter(Boolean).join(" ")));
      if (names) {
        sent = now === "new" ? await begin(text, names) : await tell({ do: "send", id, text, files: names });
        if (!sent) dropAll(ask, names);
      }
    }
    if (sent && now === "ask" && state.selected === id) {
      Object.assign(state, { view: "chat", file: null, toEnd: true });
      if (!state.chat) loadChat();
    }
    sending = false;
    if (!sent && gone) kept.set(gone, [box.value, files]);
    if (sent || gone) {
      box.value = "";
      // An answer has none, so they wait for the next message
      if (now !== "answer" || gone) files = [];
      gone = "";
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
    if (sending) {
      // Whether it was sent is not known yet, see send()
      gone = id;
      return box.blur();
    }
    if (box.value.trim() || files.length) {
      kept.set(id, [box.value, files]);
      box.value = "";
      files = [];
      grow();
    }
    // What someone goes on typing must not land with another agent
    box.blur();
  }

  function update() {
    const agent = chosen();
    if (!box.value && !files.length && state.view !== "new" && kept.has(agent?.id)) {
      [box.value, files] = kept.get(agent.id);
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
      pinned = id && (box.value.trim() || files.length) ? "ask" : null;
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
    showFiles();
    clip.hidden = now === "answer";
    clip.disabled = box.readOnly = sending;
    const text = Boolean(box.value.trim() || (files.length && now !== "answer"));
    const stops = now !== "new" && Boolean(agent?.live) && (now === "ask" || !text);
    go.classList.toggle("stop", stops);
    if (stops) go.dataset.stops = "yes";
    else delete go.dataset.stops;
    go.disabled = sending || (stops ? agent.stopping : !text || (now === "new" && !state.fresh.folder.trim()));
    go.setAttribute("aria-label", stops ? "Stop" : { new: "Start the agent", answer: "Send your answer", ask: "Send" }[now]);
    queue.hidden = !stops || !text;
    el.hidden = !state.loaded || (state.view !== "new" && !agent);
  }

  onLeave(leave, () => Boolean(box.value.trim() || files.length) || document.activeElement === box);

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
