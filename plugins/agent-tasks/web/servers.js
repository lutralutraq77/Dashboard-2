// Which server something is on. No page elements, so `node --test` can check it.
//
// On the page, the id of anything on another server has that server's name in front, such as
// "nas/a1b2". So two servers never mix up their agents, and a request finds its way by its id.

/** The server that this page comes from. */
export const HERE = "";

export const pageId = (server, id) => (server ? `${server}/${id}` : id);
export const serverOf = (id = "") => id.slice(0, Math.max(0, id.indexOf("/")));
const bare = (id) => id.slice(id.indexOf("/") + 1);

/** Where a request goes, and the request as that server knows it. */
export function route(request, server = serverOf(request.id ?? request.chat)) {
  const sent = { ...request };
  for (const name of ["id", "chat"]) if (sent[name] !== undefined) sent[name] = bare(sent[name]);
  return { server, request: sent };
}

/** An agent as the page knows it. */
export const adopt = (server, agent) => ({
  ...agent,
  id: pageId(server, agent.id),
  server,
  attempt: agent.attempt && { ...agent.attempt, group: pageId(server, agent.attempt.group) },
});

/** What a program told, with ids as the page knows them. */
export function received({ type, data, server = HERE }) {
  if (type === "agent") return { type, server, data: adopt(server, data) };
  if (type === "gone") return { type, server, data: { ...data, id: pageId(server, data.id) } };
  if (data?.agent) return { type, server, data: { ...data, agent: pageId(server, data.agent) } };
  return { type, server, data };
}

/** What is known about a server before its program has answered. */
export const blank = (id, name) => ({
  id,
  name,
  /** It does not answer. */
  down: false,
  /** Whether commands on it can be allowed from here. */
  allow: id === HERE,
  loaded: false,
  /** What is known is old, and loading it again has not worked yet. */
  stale: false,
  /** Why its agents cannot be shown, although it answers. */
  problem: "",
  /** The answer to `get: everything`, see `everything` in src/office.rs. */
  agents: [],
  models: [],
  /** Models that left the list. Agents may still use them. */
  older: [],
  /** Claude's program: its version, and how looking for a newer one went. */
  program: {},
  efforts: [],
  locals: [],
  locals_problem: null,
  tries: {},
  /** Whether Claude's models can be used there, and with which account. */
  key: false,
  account: null,
  claude: true,
  install: "",
  roles: [],
  roles_problem: null,
  buttons: [],
  buttons_problem: null,
  /** The servers where its agents can have a helper: { name, up }. */
  helpers: [],
  /** How many ways one task can be tried. */
  ways: 1,
  limit: 5,
  minutes: 60,
});

/** Takes in what the dashboard says about the servers. `sides` is changed, and the ones to load
 * are given back. A server that comes back is loaded again, because it went on in the meantime. */
export function link(sides, { own, servers }) {
  if (own) sides.get(HERE).name = own;
  for (const id of [...sides.keys()]) if (id !== HERE && !servers.some((one) => one.id === id)) sides.delete(id);
  const load = [];
  for (const { id, down, allow } of servers) {
    const side = sides.get(id) ?? blank(id, id);
    const back = !down && (side.down || !sides.has(id));
    sides.set(id, side);
    Object.assign(side, { down: Boolean(down), allow: Boolean(allow) });
    if (down) Object.assign(side, { loaded: false, problem: "" });
    if (back) load.push(id);
  }
  return load;
}

export const isUp = (side) => side.loaded && !side.down && !side.problem;

/** The servers whose agents are listed. A choice for one that is away does not count, so the
 * page is never empty because of it. */
export function shown(sides, show) {
  const up = [...sides.values()].filter(isUp);
  const only = up.filter((side) => side.id === (show === "this" ? HERE : show));
  return only.length ? only : up;
}

/** The agents of these servers. One that is on its way is on both, and is listed once: `first`
 * says which copy, if one of them is on screen. */
export function agentsOf(sides, first = "") {
  const all = sides.flatMap((side) => side.agents);
  const twin = (agent) => agent.moving && all.find((one) => one !== agent && one.moving?.id === agent.moving.id);
  return all.filter((agent) => {
    const other = twin(agent);
    return !other || agent.id === first || (other.id !== first && !agent.moving.arrived);
  });
}

/** One line for each server that is not shown because of a problem. */
export function awayLines(sides) {
  return [...sides.values()].flatMap((side) => {
    if (side.problem) return [`The agents on ${side.name} can't be shown: ${side.problem}`];
    if (!side.down) return [];
    const n = side.agents.length;
    return [`${side.name} is offline.${n ? ` ${n} agent${n === 1 ? " there is" : "s there are"} hidden until it answers.` : ""}`];
  });
}

/** A text command may begin with server=NAME. Gives the server and the command for it. */
export function forServer(command) {
  const [, server, rest] = /^server=(\S+)\s+(.+)$/s.exec(command) ?? [];
  return server ? { server, command: rest } : { server: HERE, command };
}

/** No answer came, so nobody knows whether something was done: another server is away, or a program
 * took too long. */
export const isAway = (error) => ["server_offline", "no_answer"].includes(error?.answer?.code);

/** A name for a request that may be sent more than once. */
export const newName = () => `p-${crypto.randomUUID()}`;

/** Asks another server, also when an answer gets lost. Nobody knows then whether something was
 * done, so it is sent again with the same name: the other server does it only once. Parts of a
 * move need no name, because a part that came before changes nothing. */
export async function surely(ask, request, server, pauses = [1000, 3000]) {
  // A text command has no name, so it is not sent twice
  if (request.command) pauses = [];
  const named = request.do && request.do !== "move-part" ? { once: newName(), ...request } : request;
  for (const pause of [...pauses, null]) {
    try {
      return await ask(named, server);
    } catch (error) {
      if (pause === null || !isAway(error)) throw error;
      await new Promise((again) => setTimeout(again, pause));
    }
  }
}
