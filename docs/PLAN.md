# Main dashboard: plan

## Recommendation
One Rust program with plain web files built in, for any Linux server with systemd. It is complete
by itself. Workflow, Agents and Blender are plugins.

## Milestones
Each one can be used by itself, and its check passes before the next one starts.

1. **Sign-in.** Installer, web service, root helper, settings file, action log.
   *Check:* a user not on the list is refused. The web service cannot read `/etc/shadow` or the
   Docker socket. A mistake in the settings file leaves the last working settings in use.
2. **Live readings.** Event stream, number and chart tiles, 24 hours of history.
   *Check:* values match `top`, `df` and `sensors`. A lost connection shows as old within
   6 seconds, then recovers. A source made to hang affects only its own tiles.
3. **Your own dashboards.** Layout editor, dashboards and themes as YAML, editable on the page or as text.
   *Check:* an edit by hand changes only its own lines and keeps comments. A file with a mistake
   leaves the last good version showing. A tile made to crash leaves the rest working.
4. **What runs on the server.** Containers, services, storage health, logs, Your services, search.
   *Check:* stopping a container elsewhere shows within 5 seconds. Typing a service's name and
   Enter opens its web page.
5. **Doing things.** Actions, sudo, terminal, commands and agent keys.
   *Check:* two clicks run one restart. A user or agent without rights is refused by the server.
   An agent's request does nothing until a person allows it.
6. **Finishing.** Updates screen, gauges, a click action for each tile, dashboards as files to download
   and add, tests of storage on a virtual server with real disks to break.
   *Check:* the updates match the package manager's own list. A drive that is pulled out shows within a minute.

## Plugins
- **The plugin system.** Tabs and tiles that the dashboard does not depend on.
  *Check:* a plugin that crashes, hangs or is removed leaves the dashboard working.
- **Agents.** *Check:* an agent keeps working with the page closed and through a restart. It asks
  before it runs a program, and nothing is merged until a person does it.
- **Workflow.** Built after Agents, because its AI steps use the same program.

## Not in this plan
Live Tiles, Blender, history beyond 24 hours, alerts, and everything the
feature list does not mark for the first version.

## Risks
- **The helper runs as root.** It has a fixed list of requests, checks every value, and needs a
  review by a person before the dashboard is opened to a network.
- **The watcher runs as root too**, but only ever reads. It cannot reach the network.
- **The act process has all the rights of the person.** Only the web service can reach it, so whoever
  takes over the web service can act as the people who are signed in, as far as sudo lets them
  without a password.
- **Linux versions differ.** `install/test` installs it on several of them for every change.

# AI Box for full projects: plan

Written and agreed 2026-12-31: all six, with GitHub. Where each one stands is in `STATUS.md`.

## Recommendation
Six additions to `plugins/ai-box`, and to the program `ai-box` where a wall or the box itself is involved. No new
libraries. They are built on top of the disk and memory limits, which come first.

What was missing before it, read from the code: a project keeps one chat, and "New chat" deletes the one before from the
page. Project instructions, files and changes cannot be seen or edited there. The box has Node, Python, Rust and C, no
browser and no other languages. Nothing can be sent to GitHub from the page.

## Done when
1. A project has a list of its chats. Each can be read and gone on with, also after two months and a restart.
   (Claude Code deletes its own copy after 30 days unless `cleanupPeriodDays` says otherwise.) One runs at a time.
2. A person can write the project's instructions (`CLAUDE.md`), look through its files, open, edit, add and download
   them, and start a new empty project. A link that Claude made to a file outside the project opens nothing.
3. A person sees what changed since the last commit, line by line, can put one file back, and can commit.
4. A person picks extra tools for the boxes: a browser for testing websites, Go, Java, PHP, Ruby, databases, media
   tools, or any Debian package by name. What Claude installs with npm, pip or cargo is still there in the next chat.
5. Claude's list of steps shows beside the chat. "Plan first" makes Claude write a plan and wait for a yes. Its
   questions come with buttons.
6. A person can get and send commits from and to GitHub. Claude and other agents cannot, and the key
   never enters the box.

## Not in this plan
- Opening a website that runs in the box. Claude tests it with its browser and saves pictures in the project instead.
  A live page made in the box would run in the person's own browser, outside every wall.
- Connectors and plugins, which act outside the box. Two chats at once in one project. Voice.

## Decisions
- GitHub (6): yes, agreed 2026-12-31. It is the only part that does something outside the box.

## Risks
- **Files and git.** Reading a folder that Claude can change, or running git in it, could be turned against the
  server. So both run in a box of their own, like the shell. Test: links, nested repositories and git settings that
  try to get out.
- **Sending to GitHub** has to run outside. Test: a project whose git settings and hooks were changed is refused, and
  the button shows what will be sent, and where, before it is pressed.
- **Size.** Extra tools take disk space inside the reserved area. The page says how much before they are built.

## Milestones
One for each number above, in the order 1, 2, 3, 4, 5, 6. Each has its own check and can be tried by itself.
