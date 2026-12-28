// An agent that works on two servers: it leads on this one, and a helper on the other one does
// what it asks. What the page says about that. No page elements, so `node --test` can check it.
//
// `agent.helper` and `agent.leads` are described in src/record.rs.

import { HERE, isUp } from "./servers.js";

/** In the buttons for the servers, the choice for both has this in front of the other server. */
const BOTH = "+";
export const bothWith = (id) => BOTH + id;
/** The other server of a choice for both, or "". */
export const farOf = (choice = "") => (choice.startsWith(BOTH) ? choice.slice(BOTH.length) : "");

/** The servers where an agent of this one can get a helper now. Only its own program can lead. */
export function helperSides(sides, home) {
  const names = new Set((home.helpers ?? []).map((one) => one.name));
  return sides.filter((side) => side !== home && isUp(side) && names.has(side.id));
}

/** The buttons for both, as [choice, words]. */
export const bothChoices = (far) => far.map((side) => [bothWith(side.id), far.length > 1 ? `With ${side.name}` : "Both"]);

/** What it means to work on both, as [subject, words]. `fit` is what the other server says about
 * the folder there. */
export function bothSays({ home, far, fit }) {
  const branch = !fit || fit.base ? "Each server has its own branch." : `That folder is no Git project, so the helper changes the files in it directly.`;
  const rule = far.allow ? `Commands on ${far.name} are allowed one at a time.` : `Commands on ${far.name} can only be allowed on ${far.name} itself.`;
  return [
    ["Chat", "Stays as it is."],
    ["Files", `Its files stay on ${home.name}. ${branch}`],
    ["Permissions", `Your rules on ${home.name} apply. ${rule} "Always allow" on ${home.name} does not count on ${far.name}.`],
  ];
}

/** What it means to work on one server again. */
export function aloneSays({ agent, home, name }) {
  const { started, job, seen } = agent.helper;
  const files = seen?.files.length ?? 0;
  return [
    ["Chat", started || job ? `Stays as it is. The helper on ${name} stops, and what it found goes into the chat.` : "Stays as it is. The helper has done nothing yet."],
    started && ["Files", `Its files on ${name} stay there${files ? `, on the branch ${seen.branch}` : ""}. Nothing is deleted. The helper stays in the list there, as an agent of its own.`],
    ["Permissions", `Your rules on ${home.name} apply.`],
  ].filter(Boolean);
}

/** The step that the helper works on, or "". */
export const stepThere = (agent) => agent.helper?.job?.step ?? "";

/** The side of the page where its helper works. That can be this one, if two servers are linked
 * both ways and the agent leads on the other. */
export function helperSide({ server, helper }, sides) {
  const own = sides.get(HERE);
  return server !== HERE && own?.name === helper.server ? own : sides.get(helper.server);
}

/** Why its helper cannot be reached, or "". The page and the program each may know it first. */
export function cutBy(agent, sides) {
  const { helper } = agent;
  if (!helper) return "";
  if (!isUp(helperSide(agent, sides) ?? {})) return `${helper.server} is offline`;
  return helper.away ? `The Agents plugin on ${helper.server} does not answer` : "";
}

/** One line on the helper of an agent. `cut` comes from `cutBy`. */
export function helperSays(agent, cut) {
  const { server, job, seen, started, ending } = agent.helper;
  if (ending) return cut ? `The helper stops when ${server} answers.` : "The helper is being stopped.";
  if (cut) return job ? `${cut}, so the work there waits.` : `${cut}.`;
  if (job && !job.sent) return `Its work is on the way to ${server}.`;
  if (job && seen?.asks) return `The helper on ${server} needs you.`;
  if (job && seen?.status === "paused") return `The helper on ${server} is paused.`;
  if (job) return `The helper works${seen?.doing ? `: ${seen.doing}` : "."}`;
  return started ? "The helper waits for its next work." : `The agent asks the helper when it has work for ${server}.`;
}

/** The step's server, for an agent that works on more than one. */
export const placeOfStep = (agent, step, name) => step.on || (agent.helper ? name : "");
