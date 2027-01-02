// The form for a new agent, in words: what is wrong with it, who gets what, and what the program is
// asked. No page elements here, so `node --test` can check it.

import { nameFrom } from "./box-words.js";
import { count, isLocal } from "../words.js";

/** What an agent on a server may do, in a few words. The names are in RIGHTS in ../words.js. */
export const MAY = { read: "Can't change files or run programs.", ask: "Also before a program or the internet.", edit: "Asks before a program or the internet." };

/** What a new agent in a box begins with. The fields for one on a server are `fresh` in ../store.js. */
export const blank = () => ({ task: "", place: "box", project: "", name: "", from: "", model: "", effort: "", plan: false });

/** The address of a repository that was typed as owner/name, or as an address. "" when it is neither. */
export function addressOf(typed) {
  const its = typed.trim().replace(/\/+$/, "");
  if (/^[\w.-]+\/[\w.-]+$/.test(its)) return `https://github.com/${its}`;
  return /^(https:\/\/|ssh:\/\/|[\w.-]+@[\w.-]+:)\S+$/.test(its) ? its : "";
}

const NAME = /^[\w][\w.-]*$/;
const isPlus = (typed) => typed.trim() === "" || Number(typed.trim().replace(",", ".")) > 0;

/**
 * Why it can't start, as [words, the field to go to], or null. `trouble` says why no box works now.
 * `fresh`: the fields for a server. `names`: the projects that there are.
 */
export function wrongWith(form, { trouble, names, fresh }) {
  if (!form.task.trim()) return ["Type first what the agent should do.", "task"];
  if (form.place === "box") {
    if (trouble) return [`${trouble}.`, ""];
    if (form.project === "" && !NAME.test(form.name.trim())) return ["Give the new project a name, with letters, digits, - and _.", "project-name"];
    if (form.project === "" && names.includes(form.name.trim())) return [`There is a project called ${form.name.trim()} already. Choose it from the list.`, "project"];
    if (form.project === "/folder" && !form.from.trim()) return ["Which folder should be copied?", "from"];
    if (form.project === "/git" && !addressOf(form.from)) return ["Type the repository as owner/name, or its whole address.", "from"];
    return null;
  }
  if (!fresh.with?.model) return ["Choose a cloud AI or a local AI.", "cloud"];
  if (!fresh.folder.trim()) return ["Which folder should it work in?", "folder"];
  if (fresh.problem) return [fresh.problem, "folder"];
  if (fresh.ways > 1 && fresh.about && !fresh.about.branch) return ["Trying it several ways needs a folder that uses Git.", "folder"];
  const wrong = ["limit", "minutes"].find((id) => !isPlus(fresh[id]));
  return wrong ? ["The limits are numbers above 0.", wrong] : null;
}

/** One line that says who gets what. `look` is what Claude can see in the chosen project, if that is known. */
export function sums(form, { look, name, fresh, server }) {
  if (form.place === "server") return isLocal(fresh.with?.model ?? "local:") ? "Nothing leaves your network." : `Anthropic gets the files it reads in ${fresh.folder.trim() || "your folder"} on ${server}.`;
  if (!name) return form.project === "" ? "Anthropic gets only the new project." : "Anthropic gets only the copy, without passwords and keys.";
  if (!look) return `Anthropic gets the files of ${name}, and nothing else on this server.`;
  const { hidden, files } = look;
  const some = hidden.length > 3 ? [...hidden.slice(0, 3), `${hidden.length - 3} more`] : hidden;
  return `Anthropic gets ${count(files - hidden.length, "file")} of ${name}${some.length ? `, not ${some.join(", ")}` : ""}.`;
}

/** How a project gets into the box: what the program is asked. Nothing for one that is there. */
export function bringIn(form) {
  if (form.project === "") return { do: "new", name: form.name.trim(), address: "" };
  if (form.project === "/folder") return { do: "add", path: form.from.trim() };
  if (form.project === "/git") return { do: "new", name: nameFrom(addressOf(form.from)), address: addressOf(form.from) };
  return null;
}

/** The tries of one task: each with another model, the chosen one first. */
export function triesOf(n, { model, effort, thinking }, models, role, usual) {
  const others = models.filter((one) => one !== model);
  return Array.from({ length: n }, (_, at) => {
    const its = at ? (others.length ? others[(at - 1) % others.length] : model) : model;
    return { role, model: its, effort: its === model ? effort : usual(its), thinking };
  });
}
