# Status

Update this file when a milestone changes. The plan is in `PLAN.md`.

## Pieces of "six additions to Agents"

2 of 6 done, 4 waiting to be merged. Finished means that each one works on the page and as a text command, on either server.

1. Done: agents that use your Claude plan instead of an API key.
2. Done: rings for the plan's 5-hour and weekly limits.
3. In progress, waiting to be merged: files and screenshots in a message.
4. In progress, waiting to be merged: a permission choice for each agent, such as "Read only".
5. In progress, waiting to be merged: editing and reordering waiting messages.
6. In progress, waiting to be merged: running a command from an answer, after you confirm it.

## Pieces of "two servers on one dashboard"

3 of 3 done. Finished means that you can see two servers on one page, and that agents and workflows run on either
one or on both.

1. Done: the link, both servers on every dashboard, and hiding one that does not answer.
2. Done: agents and workflows on either server, from one page.
3. Done: one agent or one workflow that works on both.

## Pieces of "AI Box as a plugin"

3 of 3 done. Finished means that everything the AI Box mock-up can do works on a page of the dashboard, with real boxes.

1. Done: what the plugin needs from the program `ai-box`, in the repository claude-box.
2. Done: the plugin itself, `plugins/ai-box/`.
3. Done: the options of Claude's own chat bar, except voice.

## Pieces of "AI Box fully sandboxed"

2 of 2 done. Finished means that nothing Claude does in its boxes can fill up or slow down the
rest of the server, and that the page shows the limits and leads you to them.

1. Done: a part of the disk for all projects, and limits on memory, processes and
   processor time, in the program `ai-box` in the repository claude-box.
2. Done: the space on the page, new projects, and moving old ones in.

## Pieces of "AI Box for full projects"

6 of 6 done. Finished means that you can take a project from an empty folder or a GitHub
repository to sent commits on the page alone, without giving Claude more than the box.

1. Done: earlier chats are kept, can be read, and can be gone on with.
2. Done: the project's files and instructions, and a new project, empty or from GitHub.
3. Done: what changed line by line, putting a file back, and committing.
4. Done: extra tools for the box, such as a browser or other languages.
5. Done: Claude's steps, "Plan first", and questions with buttons.
6. Done: getting and sending commits, which only a person can do.

## Pieces of "Files as a plugin"

7 of 7 done. Finished means that everything the Files mock-up can do works on a page of the
dashboard, with real files, on one server or two, and that nothing is ever half copied or lost.

1. Done: looking around, searching, and details with a preview.
2. Done: making, renaming, copying and moving, the Trash for 30 days, and Undo.
3. Done: uploads and downloads of any size.
4. Done: editing a text, with earlier versions and a question when someone else changed it.
5. Done: a second server, also for copies between the two.
6. Done: adding copies to AI Box, without passwords and keys.
7. Done: agents, which see only what you open and ask before each change, with rules for all
   or for one of them, and two tiles.

Changing files that belong to the system or to others is not part of it. They can only be looked at.

## Pieces of "one page for all agents"

1 of 8 done. Finished means that everything the mock-up of the combined page can do works with real agents, on the
server and in a closed box, and that the page AI Box is no longer needed. Until the last piece, both old pages keep working.

1. Done: one program for agents on the server and in a box. Projects and chats of AI Box
   stay where they are.
2. In progress, waiting to be merged: the page, with one list, one form for a new agent, and the chat. It is under
   More, "Try the new page", on the page Agents.
3. Not started: files and folders, what changed, commits, and pointing at a file with `@`.
4. Not started: the settings in one place.
5. Not started: a local model in a box. It needs a change in the program `ai-box` first.
6. Not started: a cloud model and a local one together, with names or whole tasks hidden from the cloud one, switched on
   for each agent.
7. Not started: the rules that the Files page has for folders, also for agents on the server.
8. Not started: the new page takes the place of the two old ones, and goes into the repository AI as well.

## Done

**Milestone 1, sign-in.** Installer, web service without special rights, root helper with two
requests (check a password, keep a copy of the settings), settings file, action log.

**Milestone 2, live readings.** Processor, memory, load, temperature, network, drives and
storage, each from its own source. Number and chart tiles, 24 hours of history.

**Milestone 3, your own dashboards.** Dashboards and themes are YAML files in the person's home
folder. The page edits them by dragging, with forms, or as text. A session process that runs as
the person reads and writes them.

**Milestone 4, what runs on the server.** Containers, services, timers, pools and drives, each from
its own source. Logs, line by line as they are written. Your services with links to their pages,
from containers and from `services.yaml`. Search, which opens a service's page with Enter.

**Milestone 5, doing things.** Buttons that start, stop and restart containers and services, run timers,
and restart or shut down the server, through sudo where the person's own rights are not enough. A
terminal. Commands for people and agents, agent keys, requests with Allow and Decline, and Undo for
what agents change on dashboards.

**Milestone 6, finishing.** The Updates screen: what waits, in the words of each package, which ones close
a security hole, what changes, and whether a restart is needed. It only shows them. Works with apt, dnf
and pacman. Gauges, other units, a click action for each tile, and dashboards as files to download and add.

**The look of the mock-up, second part.** Tables that sort, with buttons and a menu in each row. Details
with small lines, the Action log with a filter, all the hotkeys. Style, security, plugins and commands
open in a panel beside the tiles. The account menu says what you may do. Who may sign in, terminals, the
time until signing out and plugins have switches that run `mainlib set` and `mainlib plugin` with sudo.

**The look of the mock-up, third part.** Tiles for processes, shares, graphics cards, a UPS, usage by day and
states over time, with 30 days of history. Scrubs of pools, tests and sleep of drives, and what SMART says.
Whether a container's image has a newer version. A tile that shows what a script of the person says.

**The look of the mock-up, fourth part.** Alerts: a processor that stays busy, heat, a file system that fills
up, containers and services that end with an error, trouble with pools and drives, a UPS on battery. Everyone
has their own switches and limits, and says for themselves what they have seen. Charts mark what happened.
Alerts are only shown on the page, nothing sends them on.

**The look of the mock-up, fifth part.** Live tiles, which anything with a web request can fill: text, numbers,
progress, lists, tables, charts, logs, custom HTML, and an agent at work with its questions. Each has its own
token. A tile can also ask a web address or run a script of its person, while someone looks at it.

**The look of the mock-up, sixth part.** Virtual machines of libvirt: state, processor, memory, address, and
their text console. They start, shut down, reboot and stop by force. A service in `services.yaml` can be in one.

**Plugins.** A plugin adds a tab and tiles from its own page and program, and nothing in the
dashboard depends on one. `sudo mainlib plugin add` puts one on the server. `PLUGINS.md` explains it.

**Agents, the first plugin.** Agents that keep working when the page is closed: a plan, questions
and permissions, a queue, a branch for each agent, past chats, Claude's models and local ones. It
is in `plugins/agent-tasks/`.

**Agents, second part.** Agents fit themselves to the memory of their model, from 8,000 tokens up, and
the page shows how full it is. Roles, a pinned note, own buttons that can also send by themselves, and one task
tried up to three ways at once, compared side by side.

**Agents, new models by themselves.** The page offers the models that Claude Code on this server names, so a new
one needs no new version of the plugin. Claude Code is updated once a day while no agent works, or from More.

**Agents with your Claude plan.** Agents can use the plan that Claude Code on this server is signed in with, such as Pro or
Max, instead of an API key. The page tells how to sign in, notices it, and shows how much of the 5-hour and weekly
limits is used.

**Agents, files and permissions.** Files and screenshots go along with a message. For each agent you choose whether it may
only read, asks before each change, or changes files by itself. Messages that wait can be edited and moved, and a
command in an answer has a button that runs it after you have seen it.

**Agents, ready for a second server.** The program of the plugin can hand an agent to the same program on
another server, with its chat, plan, pinned note, role, spending and queue. Its branch goes along if the
folder there is the same Git project. A person there can use the agents here, within limits. The page lists the
agents of all linked servers, starts one on either, and moves one after a question. A server that does not
answer leaves the page by itself, with one line that says so.

**Agents on both servers.** An agent can lead on this server and give work to a helper on the other one. The plan shows
where each step is done, both share one spending limit, and what waits for a server goes on when it is back.

**In a container.** `compose.yaml` runs the dashboard with Docker Compose. `CONTAINER.md` says what works that way.
Plugins, terminals, updates, virtual machines and shares do not.

**The Blender plugin.** Blender without a display: a 3D view to move and change objects, scripts, a
render queue and undo. Each job runs locked away from the person's other files and the network. Its
`AGENTS.md` explains it.

**The Workflow plugin.** Workflows as YAML files, a canvas to edit them, and a program that runs them
with approvals, limits, schedules and alerts. Its README lists what is not there yet.

**The look of the mock-up, first part.** Seven dashboards to start with, in the order of the mock-up. The
top bar, menus, the number, services, system and log tiles, phone preview and wall display. A person who
never changed one of the seven gets newer versions of it with the program. Who had only the Overview keeps
it and adds the others with "Put back what came with the program" in the menu behind the plus.

**Two servers, first part.** Another server with this dashboard can be linked with a key and shown beside this one.
Dashboards show both or either, the part of one that does not answer hides by itself, and it can only be looked at.

**Two servers, second part.** A key can also let one person use their agents and workflows on the linked server. Workflow
shows those of both servers, starts them on either and moves them. Each change on the linked server waits for "Allow once".

**Two servers, third part, Workflow.** A plugin's program can ask its own copy on the linked server. One workflow can have
steps on both servers, and waits for one that is away.

## Next

A comparison with the mock-up, page by page, and a list of what stays different.

## How it was checked

- `install/test/run.sh` passes on Ubuntu 24.04 and 26.04 (24.04 also with a plugin), Red Hat 9 and Arch. The pull request also runs it
  on Debian 13, Fedora 45 and AlmaLinux 9.
- In a real browser: sign-in, both themes, all history lengths, phone width, a pulled network
  cable, a stopped service, a mistake in the settings, and a tile made to crash.
- Milestone 3 in a real browser: moving, splitting, resizing, tabs, undo, YAML with mistakes, a file
  changed elsewhere while editing, a stopped session process, only the keyboard, and phone width.
- Milestone 4 with a real Docker: a container stopped elsewhere showed as stopped within 2 seconds,
  and typing its name and Enter opened its page. Broken on purpose, one at a time: Docker, the
  watcher, a service, `services.yaml`, and a log without the right to read it.
- Milestone 5 with a real Docker, sudo and systemd: two clicks ran one restart, also when both came at
  the same moment. A person without rights was refused by the server. A request of an agent did
  nothing until someone pressed Allow. The terminal with `vi` and `htop`, 60,000 long lines at once, a
  shell inside a container, and phone width. Restarting with a wrong and then the right password also on
  Ubuntu 26.04, which has another program for sudo.
- The Workflow plugin in a real browser, inside the dashboard: building, running, approving, undo,
  YAML with mistakes, a file changed by hand meanwhile, both themes, and 1440, 1024 and 390 wide.
- Workflow steps on a real Docker container: logs, tests, restart, health check, update, and an
  alert when it stops.
- Both plugins installed on a virtual Ubuntu 24.04 with its own kernel: system services and a
  person's own, their logs and alerts, a ZFS snapshot, a schedule, and a power cut during a run.
- The Blender plugin with the real Blender 5.3.1 and its locked-away service, in containers with
  Ubuntu 22.04, 24.04 and 26.04, AlmaLinux 9 and Fedora 43: a new project, a render, and a script
  that tried to reach the home folder, the network, other programs and root, and could not.
- The same on Ubuntu 24.04 in a real browser: editing, scripts, animation, undo, 3,000 objects, both
  themes, phone width, and a workflow that renders. Also the program killed during a render, a script
  without an end, too little memory, a crash of Blender and a broken file.
- Workflow's AI steps through the Agents plugin and Claude's own program with a small local model
  (Qwen2.5 1.5B in llama.cpp): a summary, and a step that wrote a file.
- Memory matched `free`, processor use matched `top`, and storage matches `df` (a test compares it).
- On a virtual server with Ubuntu 26.04 and seven disks: a ZFS mirror, a RAID and a Btrfs pair, each with
  a drive taken away and brought back, a repair, damaged data, and a restart. Drive health and temperature
  matched `smartctl`. The updates matched `apt`, before and after installing some. A new Linux version
  asked for a restart, and no longer did after it.
- Updates with dnf 4 inside the installed service on Red Hat 9, and with dnf 5 under the same locks.
- One part taken away at a time: the watcher, the root helper, `apt-get`, good settings, and the web
  service itself. Only what needed it was missing, and it came back by itself.
- Pools and drives on that virtual server: starting, pausing and cancelling a scrub of ZFS and of a RAID, a
  short drive test, sleep and waking up.
- With nobody looking, the web service used 0.2% of one core and 15 MB.
- Plugins in a real browser: what the sandbox stops, a plugin switched off while it is open, a
  tile, and only the keyboard.
- Agents with Claude's own program (2.1.358) against a stand-in for the model: from a task to a
  merged branch, questions, a permission left open for five minutes, stopping, the queue, and a
  restart in the middle of work. In light, dark and phone width.
- Agents with a Claude plan: Claude Code 2.1.358 itself said how it is signed in and how much is used, with a made-up
  sign-in and a stand-in for Anthropic's server. The work of the agents came from a stand-in.
- Files and permissions with Claude's own program (2.1.358) and a stand-in for the model: it read an attached file without a
  question, asked for one elsewhere, and with "Read only" had no tool to write with. In a browser, on both servers and at
  phone width: attaching, dropping and pasting files, editing and moving messages, and running a command.
- Agents over a real link: two copies of the dashboard on one computer, and a relay between them that could cut
  the connection, make it break often, or stay silent. An agent was started on the other server and a command there
  allowed once. An agent moved both ways with a 6 MB file, and to the other server with one of 40 MB. In eight
  moves that were cut in the middle, the agent was on one server afterwards or waited for a choice, and never
  worked on both. The model was a stand-in.
- An agent on both servers in the same way: six at a time while connections broke, while answers got lost, and
  while the plugin on either side started again in the middle. Each job was done once and its answer came once.
- The second part of Agents with Claude's own program (2.1.358) against stand-ins for models that refuse
  what does not fit in their memory. It shortened chats close to the point that the page shows:

  | Memory of the model | Shown | Measured |
  | --- | --- | --- |
  | 8,000 | 5,950 | 6,301 |
  | 8,192 | 6,092 | 6,217 |
  | 16,384 | 12,185 | 12,283 |
  | 32,768 | 24,371 | 24,618 |
  | 65,536 | 48,742 | 49,315 |
  | 131,072 | 97,484 | 97,851 |

  With 8,000 one shortening was refused as too long, and the next one worked. 4,000 failed in every setup.
  Loaded at the start: about 3,500 with the light setup and 12,100 with the full one. For Claude's models the
  program shortened at 378,660 (tried with the name of Opus only), and at over 500,000 without this setting.
- In the same way: a pinned note that an agent heard in the middle of its work and its helper did not, a role, and
  changing between a model with a small memory and one with a large one. In a browser: roles, buttons, the note,
  three tries and keeping one, in light, dark and phone width.
- An agent with a real local model (Qwen3 4B in llama.cpp, without a graphics card): it read a file
  and wrote another in its own copy, very slowly. It made no plan and did not end by itself, so
  use a larger model. Qwen2.5 1.5B was turned down, because it could not use a tool.
- New models with the real Claude Code: version 2.1.250 named Opus 5, was updated to 2.1.358 from the page, and the
  list then had Opus 5.6. This needed no key and sent no message.

- Two copies of the program with a real browser: both sides, one of them, changing places, the other one stopped and
  started again, its container details, Admin, edit mode, and phone width.
- The second part in the same way: a workflow of the other server started, allowed step by step, declined and moved, an edit
  made while that server was away, and phone width. An agent with a stand-in for the model was started on the other
  server and moved here.
- The third part in the same way: one workflow with steps on both, allowed, declined, with the other server stopped and
  started during a run, with a key that does not let you allow, and phone width.
- The container on Ubuntu 24.04 with systemd, itself a container: `install/container/try.sh`. Sign-in, a changed password,
  what is shown, restarting a service and a container, the rights of each part, and with less access.

## Not checked

- The container on a server that enforces AppArmor or SELinux, on another Linux than Ubuntu, and restarting the server from it.
- Two linked servers over Tailscale or on two machines. Both copies ran on one computer.
- Updating Claude Code when it was installed in another way than with npm.
- Blender on a graphics card, `mainlib-blender get` against the real download site, and any Blender
  other than 5.3.1. The oldest it accepts is 4.2.
- An agent with one of Claude's models, and the limits of a real plan. That needs a key or a sign-in.
- Asking for the memory size against the real Ollama, llama.cpp and LM Studio. Their documented answers were tried.
- Temperature of the processor against `sensors`. Virtual servers have none.
- Pools and drives on real hardware. The disks above were virtual.
- Virtual machines with a whole system in them. The three that were tried only had their firmware running.
- The address of a virtual machine that is on the network of the house, and not behind the server. It is only
  known after the server spoke with it.
- A program inside a container that ignores Ctrl+C and Ctrl+D, such as an editor, keeps running there when
  its terminal is closed. Docker offers no way to end it without asking for the rights again.
- A real server. Everything ran in containers and one virtual server.
- A review of the root helper and the watcher by a person. Do this before opening the dashboard to a network.

## Decisions

- **The container starts the parts itself, without systemd inside**, because systemd in a container needs nearly all
  rights, and there would be two of them to mix up.
- **What a container cannot see is said, or left out.** It never shows the updates, shares or shell of the container as if
  they were those of the server.
- **In the container, the watcher asks systemd for the list of services**, because the server does not know the user of the web
  service, and turns it away.
- **A linked server can only be looked at**, apart from plugins, and its own rights decide what is seen. Its key is made and ended in a
  terminal with sudo, because it opens a server to another one.
- **Each server asks for itself.** The page only speaks to the server that you opened, so the other one needs no
  sign-in and no certificate in your browser.
- **A server counts as offline after eight seconds of silence**, so that a restart of its dashboard hides nothing.
- **Plugins work on a linked server through its own copy of the program.** So work goes on when the link is gone, and
  this server never runs anything there itself.
- **Only the person named in the key can use plugins there**, under the same Linux name. Not even root can otherwise.
- **A workflow asks before each change when someone moves it on from another server**, also behind an approval card, because
  the card says what was planned and not what runs.
- **A step on a linked server is a run of its own there.** So that server checks it, logs it and asks about it as for any
  other, and this one cannot make it do more than the page could.
- **Alerts of a linked server stay there**, because each person has their own limits on each server.
- **A script runs only after its person approved exactly this text**, on the page. So a dashboard from someone
  else, or from an agent, cannot run anything.
- **The registries of images are asked for the newest version and told nothing but the name of the image.**
  Private ones that need a password are left out.
- **An update of an image is only shown.** How a container was made is not known here, so making it again could lose
  something.
- **Who uses an NFS share is only known while a file is open**, because the server keeps no list.
- **The Updates screen changes nothing**, not even the lists: it shows the command to type. So there is no
  button to check again. It looks at the lists that the server fetched itself.
- **What changes with a package comes from the internet**, from the servers of its makers, and only when
  someone opens it. Arch publishes no such notes, and does not mark which updates are for security.
- **Limits in a dashboard file stay in the usual unit** of a reading, whichever unit the tile shows.
- **Slow commands get more time and are used less.** After a look that took long the services rest for a
  multiple of it, so a slow server is not kept busy by its dashboard.

- **A terminal tile starts its shell when you click it.** There is room for 20, and each one is logged.
- **A dashboard cannot have a button for people, settings or plugins**, because someone else can have written
  the file and given the button another name.
- **A plugin is added from a folder on this server, by a person with sudo**, in a terminal or on the page. The
  page shows what it asks for first, and what was read is what is added. It is never fetched from a web address.
- **One agents program for each person**, running as them. It starts Claude's own program once
  for each message, which is how Anthropic documents using it from other languages.
- **The API key goes to Claude's program through a file**, not its environment, where every
  command that an agent runs could read it.
- **Signing in to a Claude plan happens in a terminal**, with Claude Code's own command. Anthropic does not let other
  programs offer it. Whoever has a key keeps using it until they choose the plan.
- **An agent can never be allowed everything at once.** It always asks before it runs a program, so there is no choice such
  as "Full access".
- **A command from an answer runs as you and gets no answers to its questions**, for ten minutes at most. For
  anything else there is the terminal.
- **Attached files stay on the server they were sent to.** An agent that moves is told that they did not come along.
- **Agents never go from the plan to the key by themselves**, because the key costs money. When the sign-in has ended,
  they say so and wait.
- **The spending limit also counts for a plan**, at the prices of the API, so an agent cannot use up the plan unnoticed.
- **A permission waits in the run for ten minutes.** After that the run ends, and the answer
  starts a new one. So an answer can also come days later.
- **An agent goes on by itself after a restart**, but not twice within ten minutes.
- **An agent with a small memory gets six tools and short instructions**, under 32,000 tokens. Otherwise the
  instructions alone would fill most of it.
- **An unknown memory counts as 8,000 tokens**, the least that works. The program asks the model's server for
  the size after its first answer, because some only know it then.
- **A change to a model that needs another setup starts a new conversation**, with the last part of the old one.
  Claude's program cannot change the setup of a conversation.
- **The button "Run the tests" does not send by itself until you say so**, because each message costs money.
- **Several tries share one spending limit.** Each run gets a fair part of what is left.
- **An agent on both servers is a lead and a helper**, each with its own files and branch. Only an agent on the main
  server can lead, because its dashboard has the link. The branch of the helper stays on its server.
- **Blender's jobs run as the person, but locked away**, instead of as a user of their own, so that
  projects stay ordinary files of the person. A job works on a copy.
- **Scripts of agents in Blender wait for a person** unless the settings say otherwise.
- **An agent key reaches only plugins with commands of their own**, so far Files. Such an agent can use the dashboard, but
  not the page Agents.
- **aws-lc-rs for encryption**, because the older choice, ring, is no longer recommended by
  rustls and has no post-quantum key exchange.
- **Ports below 1024 are refused.** Opening them would need an extra right for the web service.
- **A clock that is set back starts the hour of live readings again**, because times must grow.
- **One session process for each person**, started by the root helper at sign-in and stopped at
  sign-out. The web service cannot read home folders, and does not get to.
- **Resizing only works in edit mode**, so nothing moves by accident.
- **yaml-edit changes single values, and our own code moves tiles**, because moving a tile together
  with its comments is more than the library does. Both are read again before saving, and
  refused if they do not say exactly what was asked for.
- **No libraries for Docker and systemd.** The watcher speaks to Docker's socket itself, and
  services come from `systemctl`, which every version of systemd answers the same way.
- **The watcher is apart from the helper.** One checks passwords, the other looks at things every few
  seconds, and neither needs the rights of the other.
- **Actions run in a process of their own, apart from the session process.** That one is locked down as it
  only needs files, and sudo and a shell cannot work under those locks.
- **Nothing runs twice.** Each click has its own id, one thing can only have one action at a time, and what
  counts is how the thing is afterwards, read again, not that the command ended well.
- **sudo decides, not the dashboard.** The password goes straight to it and is not kept. sudo may
  remember it for some minutes, as in a terminal, but never for an agent that acts alone.
- **Agents start with the right to ask.** They change dashboards at once, because that can be taken back.
  Restarting and shutting down the server always waits for a person, whatever `agents.yaml` says.
- **Requests, changes and notes are kept in memory only.** After a restart an agent asks again. The action
  log keeps what was done.
- **The terminal is on** for everyone who may sign in, because they have the same over SSH. `terminal: false`
  switches it off. The log says when one was opened and closed, never what was typed.
- **Our own screen for the terminal and our own MCP**, because both are small here and need no library.
- **Container logs are only for people who can read them anyway**: root and the group docker. The
  journal checks the person itself.
- **A Docker that someone stopped is left alone.** Connecting to its socket would start it again.
- **Certificates of services are not checked** when asking whether a page answers. Most home
  servers make their own, and nothing secret is sent.
- **SQLite stores minute averages only.** The last hour of full readings lives in memory.

**The AI Box plugin.** Claude Code in a closed box, one for each project folder. The page shows what Claude can see
and which sites are open, asks you when Claude wants another site, lists what was blocked, and lets you look inside.
The bar under the chat has what Claude's own chat has: the model, its effort and its thinking, files and photos,
skills, web search, research and memory. All projects share one part of the disk and one memory limit, and the page
shows how much is left. For whole projects there are earlier chats, the files, what changed, commits to and from
GitHub, extra tools for the box, and Claude's steps, plans and questions. The walls are in the program `ai-box`, which has to be installed. Its `AGENTS.md` explains it.
