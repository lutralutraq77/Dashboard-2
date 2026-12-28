import assert from "node:assert/strict";
import { test } from "node:test";
import * as servers from "./servers.js";

const { HERE } = servers;
const offline = () => Object.assign(new Error("nas does not answer."), { answer: { code: "server_offline" } });
function known(...more) {
  const sides = new Map([[HERE, { ...servers.blank(HERE, ""), loaded: true, agents: [{ id: "a1" }] }]]);
  servers.link(sides, { own: "mainlib", servers: more });
  return sides;
}
const loaded = (sides, id, ...agents) => Object.assign(sides.get(id), { loaded: true, agents: agents.map((one) => servers.adopt(id, one)) });

test("an id says where something is, and a request goes there with its own id", () => {
  assert.equal(servers.pageId("nas", "a1"), "nas/a1");
  assert.equal(servers.pageId(HERE, "a1"), "a1");
  assert.deepEqual([servers.serverOf("nas/a1"), servers.serverOf("a1"), servers.serverOf(undefined)], ["nas", HERE, HERE]);
  assert.deepEqual(servers.route({ do: "send", id: "nas/a1", text: "a/b" }), { server: "nas", request: { do: "send", id: "a1", text: "a/b" } });
  assert.deepEqual(servers.route({ get: "past-chat", chat: "nas/c1" }), { server: "nas", request: { get: "past-chat", chat: "c1" } });
  assert.deepEqual(servers.route({ do: "stop", id: "a1" }), { server: HERE, request: { do: "stop", id: "a1" } });
  assert.deepEqual(servers.route({ get: "folders", folder: "~/x" }, "nas"), { server: "nas", request: { get: "folders", folder: "~/x" } });
});

test("agents and tries with the same id on two servers are not mixed up", () => {
  const sent = { id: "a1", attempt: { group: "g1", letter: "A" } };
  assert.deepEqual(servers.adopt("nas", sent), { id: "nas/a1", server: "nas", attempt: { group: "nas/g1", letter: "A" } });
  assert.equal(servers.adopt("nas", { id: "../a1", attempt: null }).id, "nas/../a1");
  assert.equal(servers.received({ type: "agent", server: "nas", data: sent }).data.id, "nas/a1");
  assert.equal(servers.received({ type: "gone", server: "nas", data: { id: "a1" } }).data.id, "nas/a1");
  assert.deepEqual(servers.received({ type: "text", server: "nas", data: { agent: "a1", add: "x" } }).data, { agent: "nas/a1", add: "x" });
  assert.equal(servers.received({ type: "text", data: { agent: "a1" } }).data.agent, "a1");
  assert.deepEqual(servers.received({ type: "again", server: "nas", data: null }), { type: "again", server: "nas", data: null });
});

test("without another server nothing is there but this one", () => {
  const sides = known();
  assert.deepEqual(servers.shown(sides, null).map((side) => side.name), ["mainlib"]);
  assert.deepEqual(servers.awayLines(sides), []);
});

test("a server that does not answer is hidden, and loaded again when it is back", () => {
  const sides = known();
  const says = (down) => servers.link(sides, { own: "mainlib", servers: [{ id: "nas", down, allow: true }] });
  const names = (show = null) => servers.shown(sides, show).map((side) => side.name);
  assert.deepEqual(says(false), ["nas"]);
  assert.deepEqual(names(), ["mainlib"], "not before it is loaded");
  loaded(sides, "nas", { id: "a1" }, { id: "a2" });
  assert.deepEqual(says(false), [], "nothing changed");
  assert.deepEqual(names(), ["mainlib", "nas"]);
  assert.deepEqual([names("nas"), names("this")], [["nas"], ["mainlib"]]);

  assert.deepEqual(says(true), []);
  assert.deepEqual([names(), names("nas")], [["mainlib"], ["mainlib"]]);
  assert.deepEqual(servers.awayLines(sides), ["nas is offline. 2 agents there are hidden until it answers."]);

  assert.deepEqual(says(false), ["nas"]);
  assert.deepEqual(names(), ["mainlib"], "what it had is old");
  loaded(sides, "nas");
  assert.deepEqual(names("nas"), ["nas"]);
  servers.link(sides, { own: "mainlib", servers: [] });
  assert.deepEqual([...sides.keys()], [HERE]);
});

test("a server that was away from the start says so, and one that cannot be shown says why", () => {
  const sides = known({ id: "nas", down: true });
  assert.deepEqual(servers.awayLines(sides), ["nas is offline."]);
  assert.equal(sides.get("nas").allow, false);
  const other = known({ id: "nas", down: false });
  loaded(other, "nas", { id: "a1" }).problem = "It has no Agents plugin.";
  assert.deepEqual(servers.awayLines(other), ["The agents on nas can't be shown: It has no Agents plugin."]);
  assert.equal(servers.shown(other, "nas")[0].id, HERE);
});

test("an agent on its way is listed once", () => {
  const sides = known({ id: "nas" });
  sides.get(HERE).agents = [{ id: "a1", moving: { id: "v1", arrived: false } }, { id: "a2" }];
  loaded(sides, "nas", { id: "b1", moving: { id: "v1", arrived: true } }, { id: "b2", moving: { id: "v2", arrived: true } });
  const ids = (first) => servers.agentsOf([...sides.values()], first).map((agent) => agent.id);
  assert.deepEqual(ids(), ["a1", "a2", "nas/b2"]);
  assert.deepEqual(ids("nas/b1"), ["a2", "nas/b1", "nas/b2"]);
});

test("when an answer gets lost, the same request goes again under the same name", async () => {
  const sent = [];
  const ask = async (request, server) => {
    sent.push([request, server]);
    if (sent.length < 3) throw offline();
    return { ok: true };
  };
  assert.deepEqual(await servers.surely(ask, { do: "send", id: "a1" }, "nas", [0, 0]), { ok: true });
  assert.equal(sent.length, 3);
  assert.deepEqual(sent[0], sent[2]);
  assert.match(sent[0][0].once, /^p-[0-9a-f-]+$/);
  assert.equal(sent[0][1], "nas");
});

test("a text command can name a server, and is sent once", async () => {
  assert.deepEqual(servers.forServer('server=nas send id=a1 text="Hi\nyou"'), { server: "nas", command: 'send id=a1 text="Hi\nyou"' });
  for (const command of ["state", "server=nas", 'send id=a1 text="server=nas x"']) assert.deepEqual(servers.forServer(command), { server: HERE, command });
  let n = 0;
  await assert.rejects(servers.surely(async () => ((n += 1), Promise.reject(offline())), { command: "stop id=a1" }, "nas", [0, 0]));
  assert.equal(n, 1);
});

test("a refusal is not repeated, and a server that stays away ends it", async () => {
  let n = 0;
  const no = async () => ((n += 1), Promise.reject(new Error("No.")));
  await assert.rejects(servers.surely(no, { do: "send" }, "nas", [0, 0]), /No\./);
  assert.equal(n, 1);
  const away = async () => ((n += 1), Promise.reject(offline()));
  await assert.rejects(servers.surely(away, { do: "send" }, "nas", [0]), /does not answer/);
  assert.equal(n, 3);
  const names = [];
  const keep = async (request) => names.push(request.once);
  for (const request of [{ get: "move-part" }, { do: "move-part" }, { do: "send" }, { do: "send" }]) await servers.surely(keep, request, "nas");
  assert.deepEqual(names.slice(0, 2), [undefined, undefined]);
  assert.notEqual(names[2], names[3]);
});

test("a hidden server says how many agents it has", () => {
  const sides = new Map([[HERE, { ...servers.blank(HERE, "mainlib"), loaded: true }], ["nas", { ...servers.blank("nas", "nas"), down: true, agents: [{ id: "nas/a1" }] }]]);
  assert.deepEqual(servers.awayLines(sides), ["nas is offline. 1 agent there is hidden until it answers."]);
  sides.get("nas").agents.push({ id: "nas/a2" });
  assert.deepEqual(servers.awayLines(sides), ["nas is offline. 2 agents there are hidden until it answers."]);
});

test("before the dashboard has said so, no command can be allowed on another server", () => {
  assert.equal(servers.blank(HERE, "mainlib").allow, true);
  assert.equal(servers.blank("nas", "nas").allow, false);
});
