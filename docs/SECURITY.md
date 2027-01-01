# How it is kept safe

**Before you open it to a network:** no person has reviewed the parts that run as root yet. Never open it to the
internet. Use a VPN to reach it from elsewhere.

## What you can do, and what others can

- You sign in with your Linux name and password. Only names on a list may do so, whatever their password.
- Everything you do runs as you. You can do what you can do in a terminal, and no more. What needs more goes through
  sudo, which may ask for your password.
- Everyone who may sign in sees which containers and services run, and the readings of the server.
- Whatever interrupts something, such as a stop or a restart, asks first. The Action log keeps who did what.
- With a second server linked, everyone who may sign in here also sees the readings of that one. Only the person named in
  its key can use agents and workflows there.
- An AI agent has a key of its own and never more rights than its person. See [AI agents](GUIDE.md#ai-agents).

## The parts, and the rights of each

| Part | Runs as | What it can do |
| --- | --- | --- |
| Web service | A user without rights | The only part that faces the network. It cannot read passwords or home folders, or use Docker |
| Root helper | root | Checks passwords with the server's own login rules. Only the web service can reach it, and it accepts a short fixed list of requests |
| Watcher | root | Looks at Docker, libvirt, storage pools and drives. It only reads, and cannot reach the network |
| Your files | You | Reads and writes your dashboards. It ends when you sign out |
| Your actions | You | Runs buttons, scripts and terminals |
| Plugins | You, never root | The program of a plugin can do what you can do without sudo. Its page is in a sandbox that cannot reach the rest of the dashboard |

In a [container](CONTAINER.md) the same parts have the same rights, but systemd does not lock them down any further, and
the watcher can reach the network. Only the password is checked there, and not other login rules such as one-time codes.
The container as a whole can do everything on the server.

If someone took over the web service, they could act as the people who are signed in at that moment, as far as sudo
lets those people without a password.

## Signing in

- The connection always uses HTTPS.
- Five wrong passwords lock that name and address for 30 seconds, then longer each time.
- You are signed out after 15 minutes without activity. Security and sessions, under your name, shows where you are
  signed in and can sign you out everywhere.
- Requests that another website makes in your name are refused.

## A linked server

[Two servers on one page](GUIDE.md#two-servers-on-one-page) need a key, which one of them makes for the other.

- Without `--agents`, the key only lets the other server look: readings, history, lists of what runs, and the Action log as its person
  sees it. A key for root therefore shows what everyone did, so choose another person. It cannot start, stop or
  change anything, read other logs or files, or sign in.
- With `--agents alex`, the other server can also use the plugins of `alex` here that are open to this: it reads, makes and
  edits their agents and workflows, and starts them. Steps that only read run at once, so it can read what `alex` can read.
- With `--allow-once` it can also say yes to each change they ask for. **That is nearly everything that `alex` can do here without
  sudo.** Whoever takes over the other server gets it too. Leave it out if you trust that server less than this one.
  The same key also runs a command from an agent's answer, after its person has pressed Run.
- A workflow that was changed from the other server runs without those questions when you start it here yourself. Look at it
  first if you did not change it.
- The other server's plugins can ask for the same without anyone at the page, for example when a schedule there starts a
  workflow with a step here. They can never say yes: only `alex` can, on a page. A plugin needs the permission `link` for this.
- With `--allow-once` and the plugin Files on both servers, `alex` can look at, change, copy and move all files that they could use here
  without sudo, from the other server's page.
- The Action log of this server says who asked for something, and from which server.
- It stands for one person. When they may no longer sign in, it stops working. `sudo mainlib server unshare NAME`
  ends it at once.
- The server that made it keeps only a hash. The other one keeps it in `/etc/mainlib/servers.yaml`, which only root
  and the web service can read. While you run the line with the key, it is visible in the list of processes and
  stays in the history of your terminal. Run `share` again if someone else may have seen it: the old key then ends.
- The key also names the certificate of its server, so nothing in between can pretend to be that server.

## What it asks the internet

| What | When | To turn it off |
| --- | --- | --- |
| Whether images of containers have a newer version, from the places they come from | Twice a day | `check_images: false` in `/etc/mainlib/config.yaml` |
| What changes in an update, from the makers of the package | When you open that update | Nothing is asked unless you open one |
| Whether Claude Code has a newer version, which is then installed for you. Only with the Agents plugin | Once a day, while no agent works | `DISABLE_AUTOUPDATER` or `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` set to `1` under `env` in your `~/.claude/settings.json` |
| How much of your Claude plan is used. Claude Code asks Anthropic. Only with the Agents plugin, and only when you are signed in with a plan | After each message of an agent with one of Claude's models, every 5 minutes while one works, every 30 minutes otherwise, and when you open "Claude account" | Choose the API key under More, Claude account, or sign out with `claude auth logout` |

Plugins and tiles that you add can ask for more. A plugin says so before you add it.
