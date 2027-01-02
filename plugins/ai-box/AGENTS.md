# AI Box, for whoever changes it

A plugin of the dashboard. Read the `AGENTS.md` of the repository first, and `docs/PLUGINS.md` for what the
dashboard gives a plugin. It puts [AI Box](https://github.com/lutralutraq77/AI-box) on a page: Claude Code in a
closed box that sees one project folder, and reaches only the sites that a person opened.

## How it works

One program for each person, `mainlib-ai-box`, runs as that person and starts their own `ai-box`, which has to be
installed. **All the walls are in `ai-box`**: the box, the hidden files, the network guard and the lists of sites.
Never build a second one here. What a chat may reach is asked with `ai-box program ...`, a small interface made for
programs. `ai-box program help` lists it.

For a chat, `ai-box` starts Claude Code with JSON lines in and out. Claude gets one tool from us, to ask for a site.
The question goes to the page, and the answer of a person goes to `ai-box`, never to anything inside the box.

What it keeps is in `~/.local/state/mainlib/ai-box/`: the projects, their chats, and
for each project with a place on GitHub a bare repository (`git/`) that commits pass through. The sign-in, the sites and
Claude's own memory of a project belong to `ai-box`.

The program is a library too, because the Agents plugin shows the same boxes: `mainlib-agents` opens them through
`Door` (`src/door.rs`). Only one of the two programs has them at a time, from its first request until it ends. The
other one answers every request with the page where they are open (code `elsewhere`).

All projects live in one space, a part of the disk that `ai-box limits` sets apart. `ai-box program state` says where it
is (`projects`) and how full (`space`). A folder from elsewhere is copied in with `ai-box program move`, and the old
one stays. A project that was on the list before there was a space is `outside`: the page offers to move it, and
`ai-box` starts no box for it until then. A folder in the space that is on no list, such as one from the Files page,
comes on the list by itself, unless a person took it off before.

## Where things are

| File | What is in it |
| --- | --- |
| `src/settings.rs` | Limits, times, and what every chat is told. Start here |
| `src/door.rs` | Opening the boxes for this program or for Agents, never for both |
| `src/api.rs` | All requests, and which ones only a person may send |
| `src/boxes.rs` | The projects, their chats, building, signing in, removing |
| `src/chat.rs` | Claude Code's JSON lines, and tools in plain words |
| `src/planning.rs` | Claude's steps, "Plan first", and its questions with answers to pick |
| `src/past.rs` | Earlier chats: keeping them, reading them, going on with one |
| `src/desk.rs`, `src/desk.py` | Files, changes and commits. `desk.py` runs in a box of its own, never on the server |
| `src/github.rs` | Getting and sending commits, new projects and copies of repositories |
| `src/options.rs` | What a person chooses in the bar: model, effort, thinking, web search, memory. Also skills |
| `src/uploads.rs` | Files that wait for their message |
| `src/outside.rs` | Starting `ai-box`, through the person's service manager where there is one |
| `src/shell.rs` | Looking inside: a shell in a box of its own |
| `src/sites.rs` | Names of sites, and the groups such as npm |
| `src/folders.rs` | Choosing a folder that is there already |
| `src/found.rs` | Projects that were made elsewhere, such as on the Files page |
| `src/record.rs`, `src/files.rs` | What is known about a project, and saving it |
| `src/commands.rs` | The same requests as text commands |
| `src/whole_tests.rs`, `src/whole_tests/`, `src/stand-in.sh` | Whole chats with a stand-in for `ai-box` and Claude |
| `web/folder.js`, `web/changes.js` | The views Files and Changes |
| `web/bar.js` | The bar under the chat, made like the one of Claude's own chat |
| `web/app.js` | The page. Its first lines list the other files. It is built like the page of Agents |

## Rules

- **Only a person changes the walls**: folders, sites, answers to Claude's questions, the shell, and AI Box itself.
  An agent may look, and use a chat in a project that is already there. `only_people` in `api.rs` decides it.
- **Nothing that comes out of the box is trusted.** It is shown as text, or becomes a question.
- **Nothing on the server opens a project's files or runs git in its folder**, because Claude can change both, also
  the links and git's settings. It is asked of `desk.py`, in a box. The one exception is `git init`, in
  a folder without `.git` and only while no box has it open.
- **Commits cross in one file.** `desk.py` packs them, and the server's git takes the pack into the bare repository
  and sends from there, with the person's own sign-in for git. The address is the one the person agreed to, never the
  one in the project. Only a person can get, send, commit or change files. No key ever goes into a box.
- A commit from the page skips the project's git hooks, and the page says so.
- An agent may switch "Plan first" on, but only a person switches it off or says yes to a plan.
- Extra tools are the choice of a person, for all projects at once: `ai-box program tools` builds them into the box.
- **Say what is wrong with the server in plain words**, with the command that helps: `trouble()` in `web/words.js`.
- A chat lives as long as this program. When the program starts again, the page offers to go on with the last chat.
- The page may not open other pages, so Claude's sign-in address is text with a Copy button.
- **Nobody waits for a box while holding the state.** What is said to one goes through `outside::writer`.
- **What goes into the bar has to work inside the box.** Not there on purpose: voice (the person did not want it),
  connectors (they need more than the sign-in of a box, and act outside it), and adding a second folder.
- Claude Code itself says which models, levels and skills there are, in its answer to `initialize`. The list in
  `settings.rs` only counts until the first chat. A change goes to a running chat as a `control_request`.
- When something new is needed from `ai-box`, add it to `ai-box program` there first, and raise its version.
