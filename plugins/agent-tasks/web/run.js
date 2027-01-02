// Runs a command from an answer. The person sees it first, can change it, and says yes. The
// agent hears about it only when they send it what came out.

import { h, openDialog } from "/dom.js";
import { act, askRun, chosen, draw, sideOf, state, tellForm } from "./store.js";
import { patch } from "./patch.js";
import { keep } from "./windows.js";
import { outputSays, ranSays } from "./words.js";

/** Whether commands can be run where the agent is. */
export const mayRun = (side) => side.allow;

/** Opens the window with a command to run. Without one it shows the last that ran, or with `own` an
 * empty field for one that the person types. */
export function runCommand(command = "", own = false) {
  const agent = chosen();
  const { id } = agent;
  const side = sideOf(agent);
  const its = () => state.runs.get(id);
  // A command that still runs is shown first, because there is one at a time
  let shows = (!command && !own) || its()?.state === "running";
  const text = h("textarea", { id: "to-run", class: "input mono", rows: String(Math.min(12, command.split("\n").length + 1)), spellcheck: "false", autocomplete: "off", "aria-label": "Command" });
  text.value = command;
  const says = h("p", { class: "bad", role: "status" });
  const out = h("div", { class: "fields" });
  const foot = h("footer", {});
  const press = (words, onclick, more = "") => h("button", { type: "button", class: `button ${more}`, onclick }, words);

  const run = async () => {
    says.textContent = "";
    go.disabled = true;
    const answer = await tellForm({ do: "run", id, text: text.value }, (words) => (says.textContent = words));
    go.disabled = false;
    if (!answer) return;
    // Its first news may have come before this answer
    if (its()?.id !== answer.run.id) state.runs.set(id, answer.run);
    shows = true;
    draw();
    redraw();
  };
  const tellAgent = async () => {
    if (state.selected !== id) return;
    if (!(await act("send", { text: outputSays(its()) }))) return;
    Object.assign(state, { view: "chat", file: null, toEnd: true });
    dialog.close();
    draw();
  };
  const go = press("Run", run, "main");
  const stop = press("Stop", () => tellForm({ do: "run-stop", id }, (words) => (says.textContent = words)), "danger");
  const pass = press("Send this to the agent", tellAgent, "main");
  const again = press(command ? "Back to the command" : "Change and run again", () => ((shows = false), (text.value ||= its().command), redraw(), text.focus()));

  /** The buttons change only with the state, so that a press never meets one that is taken away. */
  let buttons = "";
  const footer = (name, list) => {
    if (buttons === name) return;
    buttons = name;
    foot.replaceChildren(...list);
  };

  const redraw = () => {
    const last = its();
    const running = last?.state === "running";
    if (shows && last) {
      const pre = out.querySelector("pre.output");
      const follow = !pre || pre.scrollHeight - pre.scrollTop - pre.clientHeight < 40;
      patch(
        out,
        h("div", { class: "code", "data-key": "ran" }, h("header", {}, h("span", {}, `In ${last.folder}`)), h("pre", { tabindex: "0" }, h("code", {}, last.command))),
        h("p", { "data-key": "state", role: "status" }, ranSays(last)),
        last.cut && h("p", { class: "muted small", "data-key": "cut" }, "Only the end is shown."),
        (last.output || !running) && h("div", { class: "code", "data-key": "output" }, h("pre", { class: "output", tabindex: "0" }, h("code", {}, last.output || "It printed nothing."))),
      );
      const now = out.querySelector("pre.output");
      if (now && follow) now.scrollTop = now.scrollHeight;
      footer(running ? "running" : "ended", running ? [stop] : [again, pass]);
    } else {
      patch(out, h("p", { "data-key": "about" }, "This runs on ", h("b", {}, side.name), `, as you, with everything you may do there.${own ? "" : " Look at it first: it was written by the agent."}`), h("p", { class: "muted small", "data-key": "where" }, `In ${(!agent.branch?.merged && agent.branch?.tree) || agent.folder}. It gets no answers, so a command that asks something ends.`), text);
      footer("first", [press("Cancel", () => dialog.close()), go]);
    }
  };
  const { dialog } = openDialog("Run a command", () => [out, says, foot], { wide: true });
  dialog.classList.add("run");
  keep(dialog, redraw);
  if (!shows) (own ? text : go).focus();
  askRun(id).then(() => {
    if (its()?.state === "running") shows = true;
    else if (shows && !its()) dialog.close();
    redraw();
  });
}

/** A line above the message box while a command runs, to get back to it. */
export function runningLine() {
  const run = state.runs.get(state.selected);
  if (run?.state !== "running") return null;
  return h("button", { type: "button", class: "notice", "data-key": "run", "data-do": "run-show" }, h("span", {}, "Your command runs", h("small", {}, run.command.split("\n")[0])), h("b", {}, "Show"));
}
