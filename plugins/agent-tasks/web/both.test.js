import assert from "node:assert/strict";
import { test } from "node:test";
import { aloneSays, bothChoices, bothSays, bothWith, cutBy, farOf, helperSays, helperSide, helperSides, placeOfStep, stepThere } from "./both.js";

const home = { id: "", name: "mainlib", helpers: [{ name: "nas", up: true }, { name: "pi", up: true }] };
const side = (id, more) => ({ id, name: id, loaded: true, down: false, problem: "", allow: true, ...more });
const agent = (helper) => ({ server: "", helper: { server: "nas", started: true, ending: false, away: false, job: null, seen: null, ...helper } });
const job = (more) => ({ step: null, sent: true, text: "Look", ...more });

test("only servers that answer and take helpers can be chosen", () => {
  const ids = (...sides) => helperSides([home, ...sides], home).map((one) => one.id);
  assert.deepEqual(ids(side("nas"), side("pi"), side("old")), ["nas", "pi"]);
  assert.deepEqual(ids(side("nas", { down: true }), side("pi", { problem: "x" })), []);
  // A program from before there were helpers says nothing about them
  assert.deepEqual(helperSides([side("nas")], { id: "" }), []);
});

test("a choice for both names the other server", () => {
  assert.deepEqual(bothChoices([side("nas")]), [["+nas", "Both"]]);
  assert.deepEqual(bothChoices([side("nas"), side("pi")]).map(([, words]) => words), ["With nas", "With pi"]);
  assert.equal(farOf(bothWith("nas")), "nas");
  assert.deepEqual([farOf("nas"), farOf(""), farOf()], ["", "", ""]);
});

test("before it works on both, it says what that means", () => {
  const says = (far, fit) => Object.fromEntries(bothSays({ home, far, fit }));
  const usual = says(side("nas"), { base: "main" });
  assert.equal(usual.Files, "Its files stay on mainlib. Each server has its own branch.");
  assert.match(usual.Permissions, /Commands on nas are allowed one at a time\./);
  assert.match(says(side("nas"), { base: null }).Files, /no Git project/);
  assert.match(says(side("nas", { allow: false })).Permissions, /only be allowed on nas itself/);
});

test("before the helper goes, it says what stays", () => {
  const says = (helper) => Object.fromEntries(aloneSays({ agent: agent(helper), home, name: "nas" }));
  assert.match(says({ started: false }).Chat, /nothing yet/);
  assert.equal(says({ started: false }).Files, undefined);
  assert.match(says({ started: false, job: job({ sent: false }) }).Chat, /what it found goes into the chat/);
  assert.match(says({}).Files, /stay there\. Nothing is deleted/);
  assert.match(says({ seen: { files: [{}], branch: "agent/x" } }).Files, /on the branch agent\/x\./);
});

test("one line says how the helper is", () => {
  const says = (helper, cut = "") => helperSays(agent(helper), cut);
  const seen = { asks: false, status: "running", doing: "" };
  assert.equal(says({ started: false }), "The agent asks the helper when it has work for nas.");
  assert.equal(says({}), "The helper waits for its next work.");
  assert.equal(says({ job: job({ sent: false }) }), "Its work is on the way to nas.");
  assert.equal(says({ job: job(), seen }), "The helper works.");
  assert.equal(says({ job: job(), seen: { ...seen, doing: "Running a command" } }), "The helper works: Running a command");
  assert.equal(says({ job: job(), seen: { ...seen, asks: true } }), "The helper on nas needs you.");
  assert.equal(says({ job: job(), seen: { ...seen, status: "paused" } }), "The helper on nas is paused.");
  assert.equal(says({ job: job(), seen }, "nas is offline"), "nas is offline, so the work there waits.");
  assert.equal(says({}, "nas is offline"), "nas is offline.");
  assert.equal(says({ ending: true }, "nas is offline"), "The helper stops when nas answers.");
  assert.equal(says({ ending: true }), "The helper is being stopped.");
});

test("a helper is cut off when either the page or the program cannot reach it", () => {
  const sides = (more) => new Map([["nas", side("nas", more)]]);
  assert.equal(cutBy(agent({}), sides()), "");
  assert.equal(cutBy(agent({ away: true }), sides()), "The Agents plugin on nas does not answer");
  assert.equal(cutBy(agent({}), sides({ down: true })), "nas is offline");
  assert.equal(cutBy(agent({}), new Map()), "nas is offline");
  assert.equal(cutBy({ helper: null }, new Map()), "");
});

test("two servers can each lead on the other", () => {
  const sides = new Map([["", { ...side(""), name: "mainlib" }], ["nas", side("nas")]]);
  assert.equal(helperSide(agent({}), sides).id, "nas");
  const there = { ...agent({ server: "mainlib" }), server: "nas" };
  assert.equal(helperSide(there, sides).id, "");
  assert.equal(cutBy(there, sides), "");
  // This server can be linked to one of its own name
  const twin = new Map([["", { ...side(""), name: "nas" }], ["nas", side("nas")]]);
  assert.equal(helperSide(agent({}), twin).id, "nas");
});

test("each step says where it is done, once there are two places", () => {
  assert.equal(placeOfStep(agent({}), { on: "" }, "mainlib"), "mainlib");
  assert.equal(placeOfStep(agent({}), { on: "nas" }, "mainlib"), "nas");
  // Also after the helper has gone, and with a program that knows no helpers
  assert.equal(placeOfStep({ helper: null }, { on: "nas" }, "mainlib"), "nas");
  assert.equal(placeOfStep({}, {}, "mainlib"), "");
  assert.equal(stepThere(agent({ job: job({ step: "s2" }) })), "s2");
  assert.deepEqual([stepThere(agent({})), stepThere({})], ["", ""]);
});
