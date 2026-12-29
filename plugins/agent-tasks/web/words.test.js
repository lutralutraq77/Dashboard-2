import assert from "node:assert/strict";
import { test } from "node:test";
import * as words from "./words.js";

const MINUTE = 60_000;
const step = (id, status, more = {}) => ({ id, title: `Step ${id}`, status, files: [], ...more });
const agent = (more = {}) => ({ status: "running", live: true, stopping: false, heard: 0, doing_since: 0, asks: [], steps: [step("s1", "done"), step("s2", "running"), step("s3", "queued"), step("s4", "skipped")], ...more });

test("a plan counts what is done, without the skipped steps", () => {
  assert.equal(words.progressOf(agent()), 33);
  assert.equal(words.progressOf(agent({ steps: [] })), null);
  assert.equal(words.currentStep(agent()).id, "s2");
  assert.equal(words.currentStep(agent({ steps: [step("s1", "done"), step("s2", "queued")] })).id, "s2");
  assert.equal(words.currentStep(agent({ status: "done" })), null);
});

test("the line above the chat says what goes on", () => {
  assert.equal(words.headline(agent(), 0), "Working on step 2 of 3");
  assert.equal(words.headline(agent({ steps: [] }), 0), "Working");
  assert.equal(words.headline(agent({ stopping: true }), 0), "Stopping");
  assert.equal(words.headline(agent({ status: "blocked" }), 0), "Waiting for your answer");
});

test("an agent is quiet after five minutes without a sign, but only while it works", () => {
  assert.equal(words.headline(agent(), 5 * MINUTE), "Working on step 2 of 3");
  assert.equal(words.headline(agent(), 6 * MINUTE), "No word for 6m");
  assert.equal(words.isQuiet(agent({ doing_since: 3 * MINUTE }), 6 * MINUTE), false);
  assert.equal(words.isQuiet(agent({ status: "blocked" }), 60 * MINUTE), false);
});

test("an agent rests only when its run is over", () => {
  assert.equal(words.isResting(agent({ live: false, status: "done" })), true);
  assert.equal(words.isResting(agent({ live: true, status: "done" })), false);
  assert.equal(words.isResting(agent({ live: false, status: "blocked" })), false);
});

test("times, tokens and dollars are short", () => {
  assert.deepEqual([900, 61_000, 7_500_000, 90_000_000].map(words.time), ["1s", "1m", "2h 5m", "1d 1h"]);
  assert.equal(words.ago(3000), "just now");
  assert.equal(words.ago(120_000), "2m ago");
  assert.deepEqual([[900, 40], [148_000, 200], [999_000, 600], [1_200_000, 0]].map(([input, output]) => words.tokens({ input, output })), ["940 tokens", "148k tokens", "1.0M tokens", "1.2M tokens"]);
  assert.deepEqual([1.523, 0.004, 0].map(words.dollars), ["$1.52", "under $0.01", "$0.00"]);
  assert.equal(words.count(1, "file"), "1 file");
  assert.equal(words.count(0, "file"), "0 files");
});

test("an answer says what it was made with", () => {
  const models = [{ id: "claude-opus-5-6", name: "Opus 5.6" }];
  const locals = [{ name: "qwen", think: true }, { name: "plain", think: false }];
  const label = (choice) => words.sentWith({ effort: "xhigh", thinking: false, ...choice }, models, locals);
  assert.equal(label({ model: "claude-opus-5-6" }), "Opus 5.6, extra high effort");
  assert.equal(label({ model: "local:qwen" }), "qwen, thinking off");
  assert.equal(label({ model: "local:plain" }), "plain");
  assert.equal(label({ model: "local:gone" }), "gone");
});

test("the first open question comes first", () => {
  const questions = [{ text: "A?", answer: "yes" }, { text: "B?", answer: null }];
  const asks = [{ id: "q1", need: { questions } }];
  assert.equal(words.firstNeed(agent()), null);
  assert.equal(words.firstNeed(agent({ asks })).index, 1);
  assert.equal(words.firstNeed(agent({ asks })).question.text, "B?");
  const permission = { title: "Run it" };
  assert.equal(words.firstNeed(agent({ asks: [{ id: "q2", need: { permission } }] })).permission, permission);
});

test("text that asks something back is not taken for an answer", () => {
  for (const text of ["Why do you ask?", "what is that", "Red or blue?", "explain the first one"]) assert.equal(words.readsLikeQuestion(text), true, text);
  for (const text of ["Red", "Use the second one", "island blue", ""]) assert.equal(words.readsLikeQuestion(text), false, text);
});

test("a memory size is short, and its meter shows where chats are shortened", () => {
  assert.deepEqual([8000, 8192, 12_185, 32_768, 367_000, 131_072, 1_000_000, 1_048_576].map(words.kilo), ["8k", "8k", "12k", "32k", "367k", "128k", "1M", "1M"]);
  assert.deepEqual(words.meterOf({ used: 96_040, size: 1_000_000, shorten: 367_000 }), { used: 9.6, shorten: 36.7, near: false, words: "96k of 1M" });
  assert.deepEqual(words.meterOf({ used: 10_400, size: 16_384, shorten: 12_185 }), { used: 63.5, shorten: 74.4, near: true, words: "10k of 16k, nearly full" });
});

test("a memory size says what an agent does with it", () => {
  const fit = { size: 16_384, small: false, light: true, shorten: 12_185 };
  assert.equal(words.fitSays(fit), "Light setup: 6 tools and short instructions. Older messages are shortened at 12k.");
  assert.equal(words.fitSays({ ...fit, light: false }), "Full setup, every tool. Older messages are shortened at 12k.");
  assert.match(words.fitSays(null), /not set, so it is used as if it had 8k\.$/);
  assert.equal(words.fitSays({ size: 4096, small: true }, "Other"), "4k of memory is too small. An agent needs at least 8k.");
  assert.match(words.fitSays({ size: 4096, small: true }, "Ollama"), /In Ollama, raise "Context length"/);
});

test("models that cannot be used now stay in the list, but cannot be chosen", () => {
  const state = { key: false, models: [{ id: "claude-opus-5-6", name: "Opus 5.6" }], locals: [{ name: "big", fit: null }, { name: "tiny", fit: { small: true } }] };
  const [claude, locals] = words.modelChoices(state, "local:gone");
  assert.deepEqual(claude, { label: "Claude, needs an API key", list: [["claude-opus-5-6", "Opus 5.6", true]] });
  assert.deepEqual(locals.list, [["local:gone", "gone", false], ["local:big", "big", false], ["local:tiny", "tiny (memory too small)", true]]);
  assert.deepEqual(words.modelChoices(state, "local:big")[1].list.length, 2);
  assert.deepEqual(words.usable(state), ["local:big"]);
  assert.deepEqual(words.usable({ ...state, key: true }), ["claude-opus-5-6", "local:big"]);
});

test("a model that left the list keeps its name and its place in the choice", () => {
  const models = [{ id: "claude-opus-6-1", name: "Opus 6.1" }];
  const older = [{ id: "claude-opus-5-6", name: "Opus 5.6" }];
  const claude = (now) => words.modelChoices({ key: true, models, older, locals: [] }, now)[0].list;
  assert.deepEqual(claude("claude-opus-5-6"), [["claude-opus-5-6", "Opus 5.6 (older)", false], ["claude-opus-6-1", "Opus 6.1", false]]);
  for (const now of ["", "claude-opus-6-1", "local:x"]) assert.deepEqual(claude(now), [["claude-opus-6-1", "Opus 6.1", false]]);
  assert.equal(words.sentWith({ model: "claude-opus-5-6", effort: "low" }, models, [], older), "Opus 5.6, low effort");
  assert.equal(words.claudeName("claude-odd", models), "claude-odd");
  // A role that has it can still be chosen for a new agent
  const can = (model, key = true) => words.canUse({ key, models, older, locals: [] }, model);
  assert.deepEqual([can("claude-opus-5-6"), can("claude-opus-6-1"), can("claude-opus-4"), can("claude-opus-5-6", false)], [true, true, false, false]);
});

test("the page says how Claude's program is doing", () => {
  const now = 10 * 3_600_000;
  const says = (its) => words.programSays({ version: "2.1.358", tried: now - 7_200_000, problem: "", unread: "", updating: false, by_itself: true, ...its }, now);
  assert.equal(says({}).line, "Version 2.1.358");
  assert.match(says({}).looked, /^Last looked for a newer one 2 ?h.* ago\.$/);
  assert.match(says({}).how, /once a day/);
  assert.match(says({ by_itself: false }).how, /turned off/);
  assert.equal(says({ version: "" }).line, "Version not known");
  assert.equal(says({ tried: 0 }).looked, "Not looked for a newer one yet.");
  assert.equal(says({ problem: "No network" }).line, "Needs a look");
  assert.equal(says({ unread: "Nothing" }).line, "Needs a look");
  assert.equal(says({ problem: "No network", updating: true }).line, "Being updated");
  assert.equal(says({ updating: true }).looked, "Looking for a newer one now.");
});

test("tries of one task are found, counted and kept", () => {
  const one = (letter, cost, group = "g1") => agent({ cost, attempt: { group, letter, gone: 0.5 }, branch: { base: "main", commits: 1 } });
  const [c, a, b] = [one("C", 0.09), one("A", 1.12), one("B", 0.38)];
  const all = [c, one("A", 9, "g2"), a, agent({ attempt: null }), b];
  assert.deepEqual(words.triesOf(all, b), [a, b, c]);
  assert.deepEqual(words.triesOf(all, all[3]), []);
  assert.deepEqual(words.triesOf(all, undefined), []);
  assert.equal(words.costOf([a, b, c]).toFixed(2), "2.09");
  assert.equal(words.costOf([]), 0);
  assert.equal(words.keepSays([a, b, c], b), "It is merged into main. Try A and try C stop and their branches are removed. You can't undo that.");
  assert.equal(words.keepSays([a, b], b), "It is merged into main. Try A stops and its branch is removed. You can't undo that.");
  assert.equal(words.keepSays([b], b), "It is merged into main.");
});

test("only finished work with a commit can be merged", () => {
  const can = (more, commits = 1) => words.canMerge(agent({ live: false, status: "done", branch: { commits }, ...more }));
  assert.equal(can(), true);
  assert.equal(can({}, 0), false);
  assert.equal(can({ live: true }), false);
  assert.equal(can({ status: "paused" }), false);
  assert.equal(can({ branch: null }), false);
});

test("a new entry gets a name that is free", () => {
  const list = [{ name: "New role" }, { name: "New role 2" }];
  assert.equal(words.freeName([], "New role"), "New role");
  assert.equal(words.freeName(list, "New role"), "New role 3");
});

test("with more servers the page says where an agent works", () => {
  const steps = [{ id: "s1", title: "Look", status: "done" }, { id: "s2", title: "Write it", status: "running" }];
  const one = (more) => agent({ status: "running", heard: 0, doing_since: 0, steps, asks: [], doing: "", ...more });
  assert.equal(words.headline(one(), 0), "Working on step 2 of 2");
  assert.equal(words.headline(one(), 0, "nas"), "Working on nas, step 2 of 2");
  assert.equal(words.headline(one({ steps: [] }), 0, "nas"), "Working on nas");
  assert.equal(words.headline(one({ steps: [] }), 0), "Working");
});

test("the list says in a few words how each agent is doing", () => {
  const says = (more) => words.placeOf(agent({ status: "running", asks: [], doing: "", steps: [], ...more }));
  assert.equal(says({ steps: [{ title: "Write it", status: "running" }] }), "Write it");
  assert.equal(says({ doing: "Reading a.js" }), "Reading a.js");
  assert.equal(says({}), "Getting ready");
  assert.equal(says({ asks: [{}], moving: null }), "Waiting for your answer");
  assert.equal(says({ status: "done", worked: 120_000 }), "Finished in 2m");
  assert.equal(says({ status: "failed" }), "Stopped with an error");
  assert.equal(says({ status: "paused" }), "Paused");
  assert.equal(says({ moving: { server: "nas", arrived: false } }), "Moving to nas");
  assert.equal(says({ moving: { server: "nas", arrived: true } }), "Arriving from nas");
});

test("a state that only a newer version knows does not break the page", () => {
  const odd = agent({ status: "dreaming", asks: [], heard: 0, doing_since: 0 });
  assert.deepEqual([words.markOf(odd), words.wordOf(odd), words.headline(odd, 0), words.placeOf(odd)], ["queued", "dreaming", "dreaming", "dreaming"]);
  assert.equal(words.markOf(agent({ status: "constructor" })), "queued");
});

test("an agent whose helper works waits for it", () => {
  const steps = [{ id: "s1", status: "done", title: "Look" }, { id: "s2", status: "queued", title: "Here" }, { id: "s3", status: "queued", title: "There" }];
  const seen = (more) => ({ status: "running", doing: "", asks: false, ...more });
  const agent = (helper, more) => ({ status: "ready", asks: [], steps, branch: { commits: 1 }, live: false, helper: { server: "nas", away: false, seen: seen(), job: { step: "s3" }, ...helper }, ...more });
  assert.equal(words.wordOf(agent()), "Helper works");
  assert.equal(words.markOf(agent()), "running");
  assert.equal(words.currentStep(agent()).id, "s3");
  assert.equal(words.wordOf(agent({ seen: seen({ asks: true }) })), "Helper needs you");
  assert.equal(words.markOf(agent({ seen: seen({ asks: true }) })), "blocked");
  assert.equal(words.wordOf(agent({ seen: seen({ status: "paused" }) })), "Helper is paused");
  assert.equal(words.markOf(agent({ seen: seen({ status: "paused" }) })), "blocked");
  assert.equal(words.wordOf(agent({ away: true, seen: seen({ asks: true }) })), "Waits for nas");
  // It may be at work itself, or have nothing more to wait for
  assert.equal(words.wordOf(agent({}, { status: "paused" })), words.wordOf({ ...agent(), helper: null, status: "paused" }));
  assert.equal(words.wordOf(agent({ job: null })), words.wordOf({ ...agent(), helper: null }));
  assert.equal(words.currentStep(agent({ job: null })).id, "s2");
  assert.equal(words.currentStep(agent({ job: { step: null } })).id, "s2");
});

test("the branch can be merged when the helper is done too", () => {
  const steps = [{ id: "s1", status: "done", title: "Look" }];
  const agent = { status: "done", asks: [], steps, branch: { commits: 1 }, live: false };
  assert.equal(words.canMerge({ ...agent, helper: { job: null } }), true);
  assert.equal(words.canMerge({ ...agent, helper: { job: { step: null } } }), false);
});

test("what an agent has spent counts its helper", () => {
  assert.equal(words.spentBy({ cost: 1, spent: 1.5 }), 1.5);
  assert.equal(words.spentBy({ cost: 1 }), 1);
});

const account = (more = {}, plan = {}) => ({ uses: "plan", key: false, sign_in: "claude auth login", ...more, plan: { signed_in: true, name: "Max 5x", limits: [], ...plan } });

test("the page says what pays for Claude's models", () => {
  assert.equal(words.accountSays(account()), "Uses your Max 5x plan");
  assert.equal(words.accountSays(account({}, { name: "" })), "Uses your plan");
  assert.equal(words.accountSays(account({ uses: "key", key: true })), "Uses your API key");
  assert.equal(words.accountSays(account({}, { signed_in: false })), "Not set");
  assert.equal(words.accountSays(account({ key: true }, { signed_in: false })), "Sign in to your plan again");
  const side = (more, plan) => ({ name: "nas", account: account(more, plan) });
  assert.equal(words.paidWith(side()), "your Claude plan on nas");
  assert.equal(words.paidWith(side({ uses: "key" })), "the key on nas");
  assert.match(words.dollarsSay(side()), /^Your plan covers this/);
  assert.match(words.dollarsSay(side({}, { extra: true })), /above them is charged to you/);
  // An older version on the other server says nothing about an account
  for (const other of [side({ uses: "key" }), side({}, { signed_in: false }), { name: "nas" }]) assert.equal(words.dollarsSay(other), "");
  assert.equal(words.paidWith({ name: "nas" }), "the key on nas");
  assert.equal(words.modelChoices({ key: false, models: [], locals: [], account: account() })[0].label, "Claude, needs your plan or an API key");
});

test("a limit of the plan says how full it is and when it starts again", () => {
  const now = Date.parse("2026-12-28T23:00:00Z");
  const says = (used, resets) => words.limitSays({ name: "Week", used, resets }, now);
  assert.deepEqual(says(42.9, "2026-12-29T02:30:00Z"), { name: "Week", used: 42, level: "", when: "Starts again in 3h 30m" });
  assert.deepEqual([79.9, 80, 99.9, 100].map((used) => says(used, null).level), ["", "near", "near", "full"]);
  assert.equal(says(5, null).when, "");
  assert.deepEqual(says(100, "2026-12-28T22:59:00Z"), { name: "Week", used: 0, level: "", when: "Has started again" });
  // The weekday is the one where the person is
  const later = new Date(2027, 0, 1, 9, 5);
  assert.equal(words.limitSays({ name: "Week", used: 1, resets: later.toISOString() }, later - 3 * 86_400_000).when, "Starts again Friday at 09:05");
});

test("the rings show the two main limits, and another one only when it is nearly full", () => {
  const limits = (third) => [["5 hours", 10], ["Week", 20], ["Week, Opus", third]].map(([name, used]) => ({ name, used, resets: null }));
  const side = (third, more, plan) => ({ name: "nas", account: account(more, { limits: limits(third), ...plan }) });
  const names = (side, model = "claude-opus-5-6") => words.ringsOf(side, model, 0).map((one) => one.name);
  assert.deepEqual(names(side(50)), ["5 hours", "Week"]);
  assert.deepEqual(names(side(85)), ["5 hours", "Week", "Week, Opus"]);
  assert.deepEqual(names(side(85), "local:big"), []);
  assert.deepEqual(names(side(85), ""), []);
  assert.deepEqual(names(side(85, { uses: "key" })), []);
  assert.deepEqual(names(side(85, {}, { signed_in: false })), []);
  assert.deepEqual(names({ name: "nas" }), []);
});

test("what a new agent may do follows the choice, then the role, then where it works", () => {
  const now = (more) => words.rightsOf({ chosen: "", role: null, copy: false, far: false, ...more }).now;
  assert.deepEqual([now({}), now({ copy: true })], ["ask", "edit"]);
  assert.equal(now({ role: "read", copy: true }), "read");
  assert.equal(now({ role: "read", chosen: "edit" }), "edit");
  // On another server it changes files by itself only in its own copy
  assert.equal(now({ chosen: "edit", far: true }), "ask");
  assert.equal(now({ chosen: "edit", far: true, copy: true }), "edit");
  assert.deepEqual(words.rightsOf({ far: true }).list, ["read", "ask"]);
  assert.deepEqual(words.rightsUpTo("read"), ["read"]);
});

test("how a command ended is said in words", () => {
  const says = (state, code = null) => words.ranSays({ state, code, took: 3000 });
  assert.equal(says("running"), "It runs now.");
  assert.equal(says("ended", 0), "It ended well after 3s.");
  assert.equal(says("ended", 2), "It ended with error code 2 after 3s.");
  assert.equal(says("ended"), "It ended with a crash after 3s.");
  assert.equal(says("stopped"), "You stopped it after 3s.");
  assert.match(says("too_long"), /longest a command may take/);
});

test("the agent gets the end of the output, in a fence that nothing inside closes", () => {
  const run = { command: "make", folder: "/app", state: "ended", code: 1, took: 1000, output: "a\n```\nb\n", cut: false };
  assert.equal(words.outputSays(run), "I ran this command in /app:\n```\nmake\n```\nIt ended with error code 1 after 1s.\nIt printed:\n````\na\n```\nb\n````");
  assert.match(words.outputSays({ ...run, output: " \n" }), /It printed nothing\.$/);
  const long = words.outputSays({ ...run, output: `first${"x".repeat(12_000)}` });
  assert.ok(long.includes("The end of what it printed:") && !long.includes("first"));
  assert.match(words.outputSays({ ...run, cut: true }), /The end of/);
  assert.match(words.outputSays({ ...run, state: "stopped" }), /I stopped it/);
});
