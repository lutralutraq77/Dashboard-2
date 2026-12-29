# In a container

A second way to run the dashboard, with Docker Compose. You need Docker with Compose on the server, and nothing
else: no Rust, and nothing is installed on the server itself. The [normal way](../README.md#install) can do more, so
use that one if you want the plugins or a terminal. Do not run both at once, because they want the same port.

- [Start it](#start-it)
- [What works and what does not](#what-works-and-what-does-not)
- [What it may do on your server](#what-it-may-do-on-your-server)
- [Everyday commands](#everyday-commands)
- [If something does not work](#if-something-does-not-work)

## Start it

Do this on the server.

1. Download the code:

   ```bash
   git clone https://github.com/lutralutraq77/Dashboard-2.git
   cd Dashboard-2
   ```

2. Say who may sign in. This writes your Linux name into a file called `.env`:

   ```bash
   echo "MAINLIB_USER=$USER" > .env
   ```

3. Build and start it. The first time takes some minutes:

   ```bash
   docker compose up -d --build
   ```

4. On your own computer, connect to the server and leave this running. Then open <https://localhost:8443> and sign in
   with your Linux name and password of the server.

   ```bash
   ssh -L 8443:127.0.0.1:8443 alex@SERVER
   ```

Your browser warns about the certificate, because the dashboard made it itself. To check it, compare its SHA-256
fingerprint with the one from `docker compose exec dashboard mainlib fingerprint`.

**To open it on your network or VPN**, add the server's own address before step 3, and read
[How it is kept safe](SECURITY.md) first:

```bash
echo "MAINLIB_LISTEN=192.0.2.10:8443" >> .env
```

Both lines in `.env` only count at the first start. After that, use the [commands](#everyday-commands) below.

## What works and what does not

| Part | In the container |
| --- | --- |
| Processor, memory, storage, network, temperature, processes, history, alerts | Works |
| Containers: list, start, stop, restart, logs, console | Works |
| Services and timers: list, start, stop, restart, logs | Works, on a server with systemd |
| Restarting and shutting down the server | The same way as services. Not tried |
| Your dashboards, themes, live tiles, agent keys, a linked server to look at | Works |
| Pools and drives | Linux RAID, Btrfs and the list of drives are shown. No ZFS, no SMART health, and no scrubs or tests |
| Graphics cards | Only what Linux itself tells, so not NVIDIA |
| Terminal and script tiles | No. They would run in the container and not on the server, so the page says that |
| OS updates, virtual machines, shared folders, a UPS | No. The page says that it cannot see them, if the server has them |
| Plugins: Agents, Workflow, Blender | No |

It takes the names and passwords from the server's own files. Other login rules of the server do not count here:
people from a directory such as LDAP cannot sign in, and one-time codes are not asked for. If your server asks for more
than a password, use the normal way.

## What it may do on your server

**Whoever takes over this container has the whole server.** That is so for every program that may use Docker or
systemd. The container keeps the dashboard's files together. It is not a stronger wall than the normal way.

Inside, the parts are kept apart as in the normal way: the web service faces the network and has no rights at all, and
what you do runs as you, with sudo for more. `compose.yaml` lists everything that the container gets:

| In `compose.yaml` | What it is for | Without it |
| --- | --- | --- |
| `/` as `/host`, only to read | Names and passwords, sudo rules, how full the drives are, logs | It does not start |
| `/run/docker.sock` | Containers | No containers |
| `/run/systemd` and `/run/dbus` | Services, timers, restarting the server | No services. Take out both or none |
| `/run/log` | Logs of a server that does not keep them on its drive | Those logs are empty |
| `/home` | Your dashboards, in `~/.config/mainlib`, the same as in the normal way | They are kept with Docker instead |
| `network_mode`, `pid` and `cgroup` set to `host` | Network traffic, processes, what containers use | It would show the container and not the server |
| `security_opt` | Ubuntu and Fedora otherwise block Docker and systemd | Services or containers show an error |

To only look at the server, take out the lines for Docker, systemd and dbus, and run `docker compose up -d` again. The
container then still reads every file of the server, passwords included.

## Everyday commands

Run these in the folder with `compose.yaml`.

| Command | What it does |
| --- | --- |
| `git pull && docker compose up -d --build` | Updates it. Settings and history stay |
| `docker compose logs -f` | Shows its messages |
| `docker compose exec dashboard mainlib set allow NAME` | Lets another Linux user sign in; `refuse` ends that |
| `docker compose exec dashboard mainlib set timeout 30` | Signs people out after 5, 15, 30 or 60 minutes without use |
| `docker compose cp dashboard:/etc/mainlib/config.yaml .` | Copies the settings here, to change them |
| `docker compose cp config.yaml dashboard:/etc/mainlib/ && docker compose restart` | Puts them back and uses them |
| `docker compose down` | Stops and removes it. Settings and history stay |
| `docker compose down --volumes` | Removes settings and history too. Dashboards in `/home` stay |

Where other pages say `sudo mainlib`, use `docker compose exec dashboard mainlib`.

## If something does not work

| What you see | What to do |
| --- | --- |
| It says who may sign in is missing | Is there a file `.env` with `MAINLIB_USER=` and your Linux name? |
| `path / is mounted on / but it is not a shared or slave mount` | Run `sudo mount --make-rshared /`. Servers with systemd do this themselves |
| Your name or password is refused | Is it the password of the server? Is your name allowed? After five wrong tries, wait 30 seconds or longer |
| Another program uses the port | Is the normal way installed too? Stop it with `sudo systemctl disable --now mainlib` |
| No services, or an error about systemd | Are both lines for `/run/systemd` and `/run/dbus` there? |
