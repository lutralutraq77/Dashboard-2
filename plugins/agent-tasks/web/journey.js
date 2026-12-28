// Carries an agent from one server to another. The two never talk to each other: this page takes
// what one gives and hands it to the other. The steps are in src/moves.rs. No page elements, so
// `node --test` can check it.

import { isAway, isUp, newName, surely } from "./servers.js";

/** So many parts may get lost before the move is given up. */
const MOST_LOST = 5;
/** So often a server that is still packing is asked whether it is done. */
const MOST_WAITS = 15;

/** Something went wrong, and what is true now: nothing moved, or nobody can be sure yet. */
export class Halted extends Error {
  constructor(error, sure) {
    super(error.message);
    this.hint = error.hint;
    this.answer = error.answer;
    this.sure = sure;
  }
}

/**
 * `ask(request, server)` asks one of the servers. `trip` is { id, from, to, names, have, folder,
 * model, effort, on }: ids as the servers know them, and `names` what each is called.
 * `landed(id)` is called when the agent is there but still held.
 * Gives { id, limit, asleep } with its new id. `asleep` holds why it does not go on by itself.
 */
export async function carry(ask, trip, landed = () => {}, pauses) {
  const { from, to } = trip;
  const act = (request, server) => surely(ask, request, server, pauses);
  const pack = await packed(ask, act, trip);
  const { move } = pack;
  let there;
  try {
    await hand(act, trip, move, pack.size);
    there = await act({ do: "move-in", move, size: pack.size, folder: trip.folder, server: trip.names.from, model: trip.model, effort: trip.effort }, to);
    await landed(there.id);
  } catch (error) {
    throw new Halted(error, await cancel(ask, { move, from, to, id: trip.id }, pauses));
  }
  try {
    await act({ do: "move-done", id: trip.id, move }, from);
  } catch (error) {
    // Its old server may have let it go already, so the new copy stays until that is known
    const its = await ask({ get: "moving", id: trip.id }, from).catch((problem) => ({ gone: problem.answer?.field === "id", unknown: true }));
    if (!its.gone) throw new Halted(error, !its.unknown && (await cancel(ask, { move, from, to, id: trip.id }, pauses)));
  }
  return { ...there, asleep: await wake(act, there.id, move, to, trip.on) };
}

/** Packing a large project takes longer than the dashboard waits for an answer. The agent is marked
 * as moving then, and the same request again gives the answer once it is there. */
async function packed(ask, act, { id, from, names, have }) {
  const request = { do: "move-pack", id, server: names.to, have, once: newName() };
  for (let left = MOST_WAITS; ; left -= 1) {
    try {
      return await act(request, from);
    } catch (error) {
      const its = await ask({ get: "moving", id }, from).catch(() => null);
      if (its && !its.moving) throw error;
      if (!its || !left) throw new Halted(error, false);
    }
  }
}

/** Hands over every part. The other side says how much it has, so a lost part is sent again. */
async function hand(act, { id, from, to }, move, size) {
  let lost = 0;
  for (let at = 0; at < size; ) {
    const { data } = await act({ get: "move-part", id, move, at }, from);
    const { have } = await act({ do: "move-part", move, at, data }, to);
    if (have <= at && ++lost > MOST_LOST) throw new Error("The other server does not keep what it gets.");
    at = have;
  }
}

/** Lets the agent work where it is now. Gives why it does not go on by itself, or "". */
async function wake(act, id, move, server, on) {
  try {
    await act({ do: "move-go", id, move, on }, server);
    return "";
  } catch (error) {
    if (on) await act({ do: "move-go", id, move, on: false }, server).catch(() => {});
    return [error.message, error.hint].filter(Boolean).join(" ");
  }
}

/** Puts everything back. First the new copy goes, and only when that is certain does the old one
 * work again, so that there are never two. Gives whether that worked. */
export async function cancel(ask, { move, from, to, id }, pauses) {
  try {
    await surely(ask, { do: "move-cancel", move }, to, pauses);
    await surely(ask, { do: "move-cancel", id, move }, from, pauses);
    return true;
  } catch {
    return false;
  }
}

/** What a person can do about an agent whose move stopped halfway. `other` is its copy on the
 * other server, and `up` whether that server answers. */
export function waysOut(agent, other, up) {
  if (!agent.moving) return [];
  if (other) return ["cancel"];
  if (!up) return agent.moving.arrived ? [] : ["stay"];
  return agent.moving.arrived ? ["go", "drop"] : ["cancel"];
}

/** What happened when a move ended early. `sure` means that everything is as it was before. */
export function haltSays(error, { title, from, sure }) {
  // The reason that the dashboard gives for silence is about the network, not about the agent
  const why = [error.message, !isAway(error) && error.hint].filter(Boolean).join(" ");
  if (sure) return `${why} ${title} stays on ${from.name}.`;
  return `${why} It is not certain yet whether ${title} moved. Open it ${isUp(from) ? "" : `when ${from.name} answers again `}to see what you can do.`;
}

/** What a move does, as [subject, words]. `fit` is what the other server says about the folder. */
export function moveSays({ agent, from, to, fit, limit, minutes }) {
  const files = agent.branch?.files.length ?? 0;
  const says = [["Chat", `Goes along to ${to.name} for you to read, with the plan and the pinned note. The agent itself reads only the last part.`]];
  if (!agent.branch) says.push(["Files", `It has no branch, so its files stay on ${from.name}. It goes on with what is in the folder there.`]);
  else if (fit && !fit.same) says.push(["Files", `Its branch stays on ${from.name}, because that folder is not the same Git project. ${fit.base ? "It gets a new branch there." : "It has no branch there."}`]);
  else if (fit) says.push(["Files", `Its branch goes along${files ? ` with ${files} changed file${files === 1 ? "" : "s"}` : ""}. The original stays on ${from.name}. Files that Git ignores, such as installed packages and .env, are not copied.`]);
  const rule = !to.id ? `Your rules on ${to.name} apply.` : to.allow ? `Commands on ${to.name} are allowed one at a time.` : `Commands on ${to.name} can only be allowed on ${to.name} itself.`;
  says.push(["Permissions", `${rule} "Always allow" on ${from.name} does not count there.`]);
  const less = to.id && (agent.limit > agent.cost + limit || agent.minutes > minutes);
  if (less) says.push(["Limits", `It can spend $${limit.toFixed(2)} more at most, and work ${minutes} minutes for a message, until you raise that on ${to.name}.`]);
  return says;
}
