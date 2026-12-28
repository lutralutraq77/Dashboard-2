import assert from "node:assert/strict";
import { test } from "node:test";
import { Halted, cancel, carry, haltSays, moveSays, waysOut } from "./journey.js";

const FILE = "0123456789";
const PART = 4;
const offline = () => Object.assign(new Error("nas does not answer."), { answer: { code: "server_offline" } });

/** Two servers that move an agent as src/moves.rs does. `trouble(what, server, n)` may throw
 * before, or give a function that throws after, the nth request of that kind. */
function two(trouble = () => {}) {
  const at = { here: { a1: "rests" }, nas: {} };
  let there = "";
  let open = false;
  const seen = [];
  const kinds = {
    "move-pack": ({ id }) => ((at.here[id] = "leaving"), (open = true), { move: "v1", size: FILE.length }),
    "move-in": ({ size }) => {
      if (there.length !== size) throw new Error("Not all of it is here yet.");
      at.nas.b1 = "held";
      return { id: "b1", limit: 5 };
    },
    "move-done": ({ id }) => (delete at.here[id], {}),
    "move-go": ({ id, on }) => ((at.nas[id] = on ? "works" : "rests"), {}),
    "move-cancel": ({ id }) => (id ? (at.here[id] = "rests") : ((there = ""), delete at.nas.b1), (open = Boolean(open && !id)), {}),
    moving: ({ id }) => {
      if (!at.here[id]) throw Object.assign(new Error("There is no such agent."), { answer: { field: "id" } });
      return { moving: at.here[id] === "leaving" ? { id: "v1", arrived: false } : null };
    },
  };
  const count = {};
  const ask = async (request, server) => {
    const what = request.do ?? request.get;
    const kind = `${what === "move-part" ? request.do ? "put" : "take" : what}`;
    count[kind] = (count[kind] ?? 0) + 1;
    seen.push(kind);
    const after = trouble(kind, server, count[kind]);
    let answer;
    if (kind === "take") answer = { data: FILE.slice(request.at, request.at + PART), size: FILE.length };
    else if (kind === "put") {
      if (request.at === there.length) there += request.data;
      answer = { have: there.length };
    } else answer = kinds[what](request);
    after?.();
    return answer;
  };
  return { ask, at, seen, file: () => there };
}
const TRIP = { id: "a1", from: "here", to: "nas", names: { from: "mainlib", to: "nas" }, have: [], folder: "~/app", on: true };
const go = (world, more = {}, landed) => carry(world.ask, { ...TRIP, ...more }, landed, [0, 0]);
const on = (kind, n, act) => (what, _, count) => (what === kind && (n === 0 || n === count) ? act() : undefined);
const fail = (error) => () => {
  throw error;
};

test("an agent is carried over in parts and goes on there", async () => {
  const world = two();
  const landed = [];
  const answer = await go(world, {}, (id) => landed.push(id, { ...world.at.nas }));
  assert.deepEqual(answer, { id: "b1", limit: 5, asleep: "" });
  assert.deepEqual(world.at, { here: {}, nas: { b1: "works" } });
  assert.equal(world.file(), FILE);
  assert.deepEqual(landed, ["b1", { b1: "held" }]);
  assert.deepEqual(world.seen, ["move-pack", "take", "put", "take", "put", "take", "put", "move-in", "move-done", "move-go"]);
});

test("every request may lose its answer once", async () => {
  for (const kind of ["move-pack", "take", "put", "move-in", "move-done", "move-go"]) {
    const world = two(on(kind, 1, () => fail(offline())));
    const answer = await go(world, { on: false });
    assert.equal(answer.id, "b1", kind);
    assert.deepEqual(world.at, { here: {}, nas: { b1: "rests" } }, kind);
    assert.equal(world.file(), FILE, kind);
  }
});

test("a project that takes long to pack is waited for, under one name", async () => {
  const names = new Set();
  const slow = new Error("The program took too long.");
  const world = two((what, _, n) => (what === "move-pack" && n < 5 ? fail(slow) : undefined));
  const ask = (request, server) => (request.do === "move-pack" && names.add(request.once), world.ask(request, server));
  assert.equal((await carry(ask, TRIP, undefined, [])).id, "b1");
  assert.equal(names.size, 1);

  const never = await go(two(on("move-pack", 0, () => fail(slow)))).then(assert.fail, (error) => error);
  assert.deepEqual([never.message, never.sure], [slow.message, false]);
});

test("an agent that may not leave stays as it is", async () => {
  const world = two(on("move-pack", 0, fail(new Error("The agent is working."))));
  const error = await go(world).then(assert.fail, (error) => error);
  assert.ok(!(error instanceof Halted));
  assert.deepEqual(world.seen, ["move-pack", "moving"]);
  assert.deepEqual(world.at, { here: { a1: "rests" }, nas: {} });
});

test("a refusal before it left puts everything back", async () => {
  const refused = Object.assign(new Error("There is no such folder."), { hint: "Choose another." });
  for (const [kind, n] of [["put", 2], ["move-in", 1], ["move-done", 1]]) {
    const world = two(on(kind, n, fail(refused)));
    const error = await go(world).then(assert.fail, (error) => error);
    assert.ok(error instanceof Halted);
    assert.deepEqual([error.message, error.hint, error.sure], ["There is no such folder.", "Choose another.", true], kind);
    assert.deepEqual(world.at, { here: { a1: "rests" }, nas: {} }, kind);
  }
});

test("when its old server says that it left, the move goes on", async () => {
  const world = two(on("move-done", 0, () => fail(offline())));
  assert.equal((await go(world)).id, "b1");
  assert.deepEqual(world.at, { here: {}, nas: { b1: "works" } });
});

test("when nobody can say whether it left, its copy there is kept", async () => {
  const world = two((what) => (what === "moving" ? fail(offline())() : what === "move-done" ? fail(offline()) : undefined));
  const error = await go(world).then(assert.fail, (error) => error);
  assert.equal(error.sure, false);
  assert.deepEqual(world.at, { here: {}, nas: { b1: "held" } });
  assert.ok(!world.seen.includes("move-cancel"));
});

test("while its new copy may still be there, the old one does not work again", async () => {
  const gone = (what, server) => {
    if (server === "nas" && what !== "put" && what !== "move-in") throw offline();
    return what === "move-in" ? fail(offline()) : undefined;
  };
  const world = two(gone);
  const error = await go(world).then(assert.fail, (error) => error);
  assert.equal(error.sure, false);
  assert.deepEqual(world.at, { here: { a1: "leaving" }, nas: { b1: "held" } });
  assert.equal(await cancel(two().ask, { move: "v1", from: "here", to: "nas", id: "a1" }), true);
});

test("a server that keeps losing parts ends the move", async () => {
  const world = two();
  const ask = async (request, server) => (request.do === "move-part" ? { have: 0 } : world.ask(request, server));
  await assert.rejects(carry(ask, TRIP, undefined, []), /does not keep what it gets/);
  assert.deepEqual(world.at.here, { a1: "rests" });
});

test("an agent that cannot go on there arrives anyway and says why", async () => {
  const world = two(on("move-go", 1, fail(Object.assign(new Error("There is no key."), { hint: "Add one." }))));
  assert.equal((await go(world)).asleep, "There is no key. Add one.");
  assert.equal(world.at.nas.b1, "rests");
});

test("a move that stopped halfway has a way out, and never a silent second copy", () => {
  const moving = (arrived) => ({ moving: { id: "v1", arrived } });
  assert.deepEqual(waysOut({ moving: null }, undefined, true), []);
  assert.deepEqual(waysOut(moving(false), moving(true), true), ["cancel"]);
  assert.deepEqual(waysOut(moving(false), undefined, true), ["cancel"]);
  assert.deepEqual(waysOut(moving(false), undefined, false), ["stay"]);
  assert.deepEqual(waysOut(moving(true), undefined, true), ["go", "drop"]);
  assert.deepEqual(waysOut(moving(true), undefined, false), []);
});

test("before a move the page says what goes along", () => {
  const agent = { branch: { files: [{}, {}] }, limit: 5, cost: 1, minutes: 60 };
  const [main, nas] = [{ id: "", name: "mainlib", allow: true }, { id: "nas", name: "nas", allow: true }];
  const says = (more) => Object.fromEntries(moveSays({ agent, from: main, to: nas, fit: { same: true, base: "main" }, limit: 5, minutes: 60, ...more }));
  assert.match(says({}).Files, /goes along with 2 changed files\. The original stays on mainlib/);
  assert.match(says({ agent: { ...agent, branch: { files: [{}] } } }).Files, /with 1 changed file\./);
  assert.match(says({ fit: { same: false, base: "main" } }).Files, /stays on mainlib.*It gets a new branch there\./);
  assert.match(says({ fit: { same: false, base: null } }).Files, /It has no branch there\./);
  assert.equal(says({ fit: null }).Files, undefined, "not known before a folder is chosen");
  assert.match(says({ agent: { ...agent, branch: null } }).Files, /^It has no branch/);
  assert.match(says({}).Permissions, /^Commands on nas are allowed one at a time\. "Always allow" on mainlib/);
  assert.match(says({ to: { ...nas, allow: false } }).Permissions, /only be allowed on nas itself/);
  assert.match(says({ from: nas, to: main }).Permissions, /^Your rules on mainlib apply/);
  assert.equal(says({}).Limits, undefined);
  assert.equal(says({ agent: { ...agent, limit: 6 } }).Limits, undefined, "exactly what is allowed there");
  assert.match(says({ agent: { ...agent, limit: 20 } }).Limits, /\$5\.00 more at most, and work 60 minutes/);
  assert.match(says({ agent: { ...agent, minutes: 90 } }).Limits, /60 minutes/);
  assert.equal(says({ agent: { ...agent, limit: 20 }, from: nas, to: main }).Limits, undefined);
});

test("a move that ended early says where the agent is, or when that can be seen", () => {
  const away = Object.assign(new Error("nas does not answer."), { hint: "The network says no.", answer: { code: "server_offline" } });
  const full = Object.assign(new Error("The disk of nas is full."), { hint: "Make room first." });
  const nas = { name: "nas", loaded: true, down: false, problem: "" };
  const says = (error, sure, more) => haltSays(new Halted(error, sure), { title: "Tidy up", from: { ...nas, ...more }, sure });
  assert.equal(says(full, true), "The disk of nas is full. Make room first. Tidy up stays on nas.");
  assert.equal(says(away, false), "nas does not answer. It is not certain yet whether Tidy up moved. Open it to see what you can do.");
  assert.equal(says(away, false, { down: true }), "nas does not answer. It is not certain yet whether Tidy up moved. Open it when nas answers again to see what you can do.");
});
