# Agents, for whoever changes it

A plugin of the dashboard. Read the `AGENTS.md` of the repository first, and `docs/PLUGINS.md` for
what the dashboard gives a plugin. The page is called Agents. Its id is `agent-tasks`.

## How it works

One program for each person, `mainlib-agents`, runs as that person. For each message it starts
Claude's own program (`claude -p`), reads its JSON lines and resumes the same conversation the next
time. The agent reports its plan and asks for permission through a small tool server, which is the
same program started as `mainlib-agents mcp` and talks to it over a socket.

What it keeps is in `~/.local/state/mainlib/agent-tasks/`: `agents/` (a record and a log for each, and `files/` that came with
its messages), `uploads/` (files whose message is not sent yet, for a day at most),
`chats/`, `models.json` (Claude's models, and the version of its program), `trees/` (each agent's own copy of a project), `steps/` (results for Workflow), `key` and
`trusted.json`. `plan.json` is what Claude's program last said about the person's plan, and `plan-chosen` is there when
agents use the plan although there is a key. `leaving/` and `arriving/` hold agents on their way to or from another server, and
`answered.json` what was answered to requests that may come twice. In `~/.config/mainlib/` are the lists that a person may also edit by hand: local
models in `agents.yaml`, roles in `agent-roles.yaml` and own buttons in `agent-buttons.yaml`.

Agents in a closed box are those of the AI Box plugin, which is used here as a library (`boxes.rs`). A request with
`in: "box"` goes to its `api.rs`, and its news comes back in an event called `box`. They open with the first such
request. Nothing of them reaches another server.

How much a model remembers decides everything about its setup: which tools an agent gets, how long
an answer may be, and when older messages are shortened. `memory.rs` works all of that out from
the one size. Claude's program thinks that a model it does not know has a million tokens, so it is
told the real size, or a long chat would fail instead of being shortened.

## Where things are

| File | What is in it |
| --- | --- |
| `src/settings.rs` | The first models, limits, waiting times, and what agents are told about the page. Start here |
| `src/record.rs` | What is known about an agent, and the rules for plan, queue and permissions |
| `src/office.rs` | All agents of a person: start, stop, queue, merge, chats |
| `src/boxes.rs` | Agents in a closed box: passing requests on, and their news back |
| `web/together.js` | One list for agents on a server and in a box, for the new page (tested) |
| `src/tries.rs` | One task tried several ways: starting, sharing the money, keeping one |
| `src/attach.rs` | Files in messages: uploading, giving them to the agent, and which reads need no question |
| `src/shell.rs` | A command from an answer that the person runs |
| `src/moves.rs` | Moving an agent to another server. Its first lines list the steps |
| `src/link.rs` | What a person may do here from the dashboard of another server |
| `src/helpers.rs` | An agent on both servers: the side of the one that leads, and the courier that visits its helper |
| `src/helping.rs` | The same on the side of the helper, and the only requests that a program may make here |
| `src/once.rs` | Requests that may come twice, and are done once |
| `src/auto.rs` | What happens without a person: buttons that send by themselves, the pinned note, learning a memory size |
| `src/memory.rs` | What follows from the size of a model's memory, and asking a server for it |
| `src/lists.rs` | Roles and own buttons, as YAML files |
| `src/run.rs` | One run of Claude's program, questions and permissions |
| `src/stream.rs` | Reads Claude's JSON lines and puts tools in plain words |
| `src/claude.rs` | Finds Claude's program and starts it with the right options |
| `src/models.rs` | Which of Claude's models there are: asks Claude's program, and keeps the list |
| `src/plan.rs` | The person's Claude plan: is the program signed in with it, and how much of its limits is used |
| `src/update.rs` | Keeps Claude's program up to date, while no agent works |
| `src/tools.rs` | The tools an agent reports with |
| `src/git.rs` | Copies, commits, changes and merging |
| `src/local.rs` | Local models, and the check that their address is on an own network |
| `src/api.rs`, `commands.rs` | Requests of the page, and the same as text commands |
| `src/step.rs` | `mainlib-agents step`: one AI step for the Workflow plugin |
| `src/files.rs` | Saving and reading |
| `src/whole_tests.rs`, `whole_tests/` | Whole runs with a stand-in for Claude's program |
| `web/app.js` | The page. Its first lines list the other files |
| `web/one/` | The new page, for agents on servers and in boxes, until it takes the place of the old one. The first lines of its `app.js` list the other files, and it uses many of `web/` |

## Rules

- **Only people answer, allow, merge, skip, reorder, stop and continue.** The list is `ONLY_PEOPLE`
  in `api.rs`. A new request that decides for a person goes in it.
- **An agent that may only read gets no tool for more**, and `permit()` in `run.rs` refuses the rest without asking. What
  each choice means is `Rights` in `record.rs`. From another server a person can only allow less.
- **A command that a person runs is theirs, not the agent's.** They see it first. The agent hears nothing of it unless they
  send it the output. Its programs end with it, and letters that show nothing are refused.
- **An attached file is read without a question, and only that file.** It is not in the project, so no commit takes it along.
- **The key never leaves.** It is not in an answer, a log, the environment or an argument.
- **The sign-in to a Claude plan is Claude's own.** Anthropic does not let other programs offer it or handle it, so the
  person runs `claude auth login` in a terminal. Never add a form for it, and never read the file it leaves, only its
  size and time. What the program says about the account goes to the page without the address.
- **The account that a person chose is never swapped.** When the sign-in has ended, an agent does not go on with the
  key, and a run for the plan that starts with a key is stopped before it can cost anything (`Why::Key`). The program says nothing about other accounts, such as Bedrock, so
  `brings_account()` in `claude.rs` looks for those in the settings of a trusted project.
- **Nothing from a project folder runs before the person trusts it.** See `claude.rs`.
- **A merge is all or nothing**, and only for an agent that has stopped.
- **A step for Workflow never runs twice.** If it is not sure, it says `unknown`.
- **Only a person keeps a try.** Keeping one removes the others with their branches.
- **A button sends by itself once** for each job a person gave, and only if files changed. Its own
  message never sets off another one.
- **A role is copied into its agent**, so changing the role later changes no agent.
- **A model that left the list still works** for the agents and roles that have it.
- **The program is only updated while no agent works**, here or for a step of Workflow: `in_use()` in
  `update.rs` is held during every run.
- **Another server is another computer.** A request from it has `via`, and only what `link.rs` names is
  done. What it sends of an agent goes through `welcome()` in `moves.rs`: no permissions, no paths, and
  nothing that Git could read as an option. The project's own rules in its branch stay off until a person
  here trusts the folder again.
- **An agent never works on two servers.** From `move-pack` until `move-go` it rests on both. One that works "on
  both" is two agents: one leads on the server whose dashboard has the link, and a helper works on the other.
- **A job for a helper is done once.** It keeps its name until the answer is here, so asking again is safe. A
  refusal with the code `server_offline` or `no_answer` means that nas cannot be reached now. Every other one is an answer.
- **A helper always hears that it is over.** Until its server has answered, the key of one that was given up or whose lead
  was removed stays in `farewells.json`.
- **A helper is an agent like any other there.** It has its own rules and asks the person there. Its lead is a program, so it
  can never allow anything, and people can stop the helper or talk to it.
- **Both spend from the limit of the lead.** The half for the helper is set aside for as long as it is there.
- **On the page, an id says which server it is on.** `nas/a1` is `a1` on nas. `send()` and `tell()` in
  `web/store.js` find the way by it. A request without an id, such as one for folders, names the server.
  `here()` has the models, roles and buttons of the agent on screen, and `home` those of this server.
- **A server that goes away takes nothing else with it.** `settle()` in `web/store.js` chooses what is on
  screen then, and `safely()` in `web/app.js` hides a server whose agents cannot be drawn.
- **On the new page, an id that begins with `box:` is a chat in a box.** `current()` in `web/one/screen.js` gives an
  `agent` for a server, or a `project` for a box. Opening the page takes the boxes from the AI Box page, see `door.rs` there.
- **On the new page nothing sets a listener on what is drawn**, because `patch()` keeps the elements that are there. A
  button has `data-do`, a field `data-set` and its value in `data-value`, a form `data-form`.
- **No sample data.** What an agent did not report is left out.

## Recipes

**Change a limit.** `settings.rs`.

**A new model of Claude** needs no change here: the list comes from Claude's program. `MODELS` in
`settings.rs` is only what the page shows until that has answered, and what an older program does not know
yet. Move it along when you are there anyway. The usual effort of a kind of model is in `usual_effort()`.

**Support another program for local models.** Its place for the memory size goes in `ask()` in
`memory.rs`, and its name and address in `RUNNERS` in `web/models.js`.

**After an update of Claude's program.** It updates by itself, so look now and then. Check that it still
answers `ask()` in `models.rs` with its models, that `problem_in()` in `update.rs` still understands what
`claude update` prints, that `plan.rs` still understands `claude auth status` and the answer to `get_usage`, that a run
still begins with a line that has `apiKeySource` (`none` for a plan), and that it still shortens a chat where the page says:
`PROGRAM_STOPS` and `PROGRAM_KEEPS` in `memory.rs`. How it was measured is in `docs/STATUS.md`.

**Add something the page can do.** Add it to `act()` or `get()` in `api.rs`, to `COMMANDS` in
`commands.rs`, and to `ACTIONS` in `web/app.js`. A button names it with `data-do`.

**Try the page.** `cargo build`, then `mainlib web` with `--plugins` as in `docs/PLUGINS.md`.

**Test.** `cargo test -p mainlib-agents` and `node --test 'plugins/agent-tasks/web/*.test.js'`.
The tests never start the real Claude program or reach the internet.
