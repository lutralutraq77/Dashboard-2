#!/usr/bin/env bash
# Starts the dashboard with docker compose and tries it. It adds people and a service to the
# server it runs on, so only use one that is thrown away afterwards, with systemd and Docker:
#   sudo bash install/container/try.sh --on-a-throwaway-server
# The image must be there already: docker compose build
set -uo pipefail
cd "$(dirname "$0")/../.." || exit
[ "${1:-}" = --on-a-throwaway-server ] || { echo "This changes the server. Read the first lines of this file."; exit 2; }
[ "$(id -u)" = 0 ] || { echo "Run it with sudo"; exit 2; }
FAILED=0
ok() { if [ "$1" = "$2" ]; then echo "ok    $3"; else echo "WRONG $3: expected $2, got $1"; FAILED=1; fi; }
has() { if [[ "$1" == *"$2"* ]]; then echo "ok    $3"; else echo "WRONG $3: no \"$2\" in: ${1:0:600}"; FAILED=1; fi; }

AT=https://127.0.0.1:8443
NAME=mainlib-try
export COMPOSE_PROJECT_NAME="$NAME" MAINLIB_USER=pat
FILE="$(mktemp -p . compose-try-XXXX.yaml)"
trap 'docker compose down --volumes >/dev/null 2>&1; docker rm -f try-box >/dev/null 2>&1; rm -f "$FILE"' EXIT
call() { curl -sk -m 25 --noproxy '*' -H "Origin: $AT" -H 'Content-Type: application/json' "$@"; }
sign_in() { call -o /tmp/answer -w '%{http_code}' -c /tmp/cookie -d "{\"user\":\"$1\",\"password\":\"$2\"}" "$AT/api/login"; }
get() { call -b /tmp/cookie "$AT/api/$1"; }
in_it() { docker compose exec -T dashboard "$@"; }
told() { for _ in $(seq 20); do SEEN="$(get capabilities)"; [[ "$SEEN" == *"$1"* ]] && break; sleep 1; done; has "$SEEN" "$1" "$2"; }
act() { call -b /tmp/cookie -d "{\"id\":\"$1\",\"op\":\"$2\",\"target\":\"$3\",\"confirm\":true${4:+,\"password\":\"$4\"}}" "$AT/api/actions"; }
stream() { timeout 4 curl -skN --http1.1 --noproxy '*' -b /tmp/cookie -H "Origin: $AT" -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' "$AT/api/$1" | tr -d '\0'; }
runs_as() { ps -eo user:20,args | awk -v role="$1" '$2 == "/usr/local/bin/mainlib" && $3 == role {print $1}'; }

for name in pat kim; do useradd -m -s /bin/bash "$name"; echo "$name:right-$name" | chpasswd; done
groupadd -f docker; usermod -aG systemd-journal,docker pat
echo 'pat ALL=(ALL:ALL) ALL' >/etc/sudoers.d/try-pat; chmod 0440 /etc/sudoers.d/try-pat
printf '[Unit]\nDescription=Only a try\n[Service]\nExecStart=/bin/sh -c "echo a secret line; exec sleep 9999"\n' >/etc/systemd/system/try-demo.service
systemctl daemon-reload; systemctl start try-demo
docker run -d --name try-box mainlib-dashboard sh -c "echo a boxed line; exec sleep 9999" >/dev/null

echo "- Starting"
has "$(MAINLIB_USER='' docker compose run --rm -T dashboard 2>&1)" "say who may sign in" "will not start without knowing who may sign in"
has "$(MAINLIB_USER=nobody-here docker compose run --rm -T dashboard 2>&1)" "no Linux user called nobody-here" "or with a name that the server does not know"
docker compose up -d --no-build --wait >/tmp/out 2>&1; ok $? 0 "starts, and answers"
ok "$(ls -d /etc/mainlib /usr/local/bin/mainlib /etc/pam.d/mainlib 2>/dev/null)" "" "and leaves nothing on the server outside of Docker"

echo "- Sign-in"
ok "$(sign_in pat right-pat)" 200 "the person on the list signs in with their password of the server"
ok "$(sign_in pat wrong)" 401 "a wrong password is refused"
ok "$(sign_in kim right-kim)" 401 "someone not on the list is refused"
in_it mainlib set allow kim >/dev/null; sleep 2
ok "$(sign_in kim right-kim)" 200 "until they are allowed, without a restart"
echo "kim:new-kim" | chpasswd; sleep 7
ok "$(sign_in kim right-kim)" 401 "an old password stops working"
ok "$(sign_in kim new-kim)" 200 "and the new one works within seconds"

echo "- What it shows is the server, not the container"
sign_in pat right-pat >/dev/null
touch /etc/nologin; ok "$(sign_in pat right-pat)" 401 "nobody signs in while /etc/nologin is there"; rm /etc/nologin
sign_in pat right-pat >/dev/null
told '"about":"Only a try"' "services are listed"
told '"name":"try-box"' "containers are listed"
SEEN="$(get capabilities)"
has "$SEEN" "\"hostname\":\"$(uname -n)\"" "the name is right"
has "$SEEN" "\"os\":\"$(. /etc/os-release; echo "$PRETTY_NAME")\"" "and so is the kind of Linux"
has "$SEEN" '"command":"dockerd"' "processes of the server are listed"
if [[ "$SEEN" == *'"path":"/host'* ]]; then ok bad good "drives have the names of the server"; else ok 1 1 "drives have the names of the server"; fi
has "$SEEN" 'the dashboard runs in a container and cannot see these' "what it cannot see is said"
has "$(stream 'logs?of=service:try-demo')" "a secret line" "the log of a service opens"
has "$(stream 'logs?of=container:try-box')" "a boxed line" "and that of a container"

echo "- Doing things"
pid_of() { systemctl show -p MainPID --value try-demo; }
BEFORE="$(pid_of)"
has "$(act first-one service.restart try-demo)" '"needs":"password"' "sudo wants a password"
has "$(act second-one service.restart try-demo right-pat)" 'try-demo is running.' "and then restarts a service of the server"
ok "$([ "$(pid_of)" != "$BEFORE" ] && echo yes)" yes "which really happened"
started() { docker inspect -f '{{.State.StartedAt}}' try-box; }
BEFORE="$(started)"
has "$(act third-one container.restart try-box)" '"ok":true' "a container restarts"
ok "$([ "$(started)" != "$BEFORE" ] && echo yes)" yes "which really happened too"
has "$(act ninth-one container.stop mainlib-dashboard)" 'This is the dashboard itself' "it does not stop itself"
has "$(stream 'terminal?columns=80&rows=24')" 'runs in a container' "a terminal says why there is none"
has "$(in_it mainlib plugin add /x 2>&1)" 'plugins do not work' "and so do plugins"
sign_in kim new-kim >/dev/null; BEFORE="$(pid_of)"
has "$(act fourth-one service.restart try-demo new-kim)" 'not in the sudoers file' "someone without sudo is refused by sudo"
ok "$(pid_of)" "$BEFORE" "and nothing happened"

echo "- Rights of the parts"
PID="$(pgrep -f '^/usr/local/bin/mainlib web$')"
ok "$(awk '/^Uid/ {print $2, $3, $4, $5}' "/proc/$PID/status")" "60900 60900 60900 60900" "the web service does not run as root"
ok "$(awk '/^(Cap|NoNewPrivs|Groups)/ {print $2}' "/proc/$PID/status" | sort -u | xargs)" "0000000000000000 1" "has no rights or groups, and cannot gain any"
as_web() { in_it setpriv --reuid mainlib --regid mainlib --clear-groups "$@" >/dev/null 2>&1; echo $?; }
ok "$(as_web cat /host/etc/shadow)$(as_web cat /etc/shadow)" 11 "it cannot read passwords"
ok "$(as_web docker ps)" 1 "it cannot use Docker"
ok "$(as_web touch /etc/mainlib/config.yaml)" 1 "it cannot change its settings"
ok "$(as_web cat /etc/mainlib/tls/key.pem)" 0 "it can read its own key"
ok "$(in_it setpriv --reuid pat --regid pat --init-groups curl -s --unix-socket /run/mainlib-helper.sock http://x >/dev/null 2>&1; echo $?)" 7 "people cannot reach the helper"
ok "$(in_it ls /host/run)" "" "sockets of the server that are not in compose.yaml are hidden"
ok "$(in_it touch /host/try 2>/dev/null; echo $?)" 1 "the files of the server cannot be changed"
call -b /tmp/cookie -o /dev/null -d '' "$AT/api/logout-all"; sleep 2
sign_in pat right-pat >/dev/null; get dashboards >/dev/null; act fifth-one container.start try-box >/dev/null
ok "$(runs_as session) $(runs_as act)" "pat pat" "what a person does runs as them"
ok "$(stat -c '%U %a' /home/pat/.config/mainlib/dashboards/overview.yaml)" "pat 600" "their dashboards are in their own home"
stream 'logs?of=service:try-demo' >/dev/null & sleep 1; call -b /tmp/cookie -o /dev/null -d '' "$AT/api/logout-all"; sleep 3
ok "$(runs_as session)$(runs_as act)$(pgrep -a journalctl)" "" "and it ends when they sign out, with what it started"

echo "- Failures and updates"
kill -KILL "$PID"; sleep 4
ok "$(sign_in pat right-pat)" 200 "after a crash the web service starts again"
PRINT="$(in_it mainlib fingerprint)"
in_it rm /etc/mainlib/tls/cert.pem; docker compose restart >/dev/null 2>&1; sleep 3
ok "$(sign_in pat right-pat)" 200 "with half a certificate it makes a new one"
ok "$([ "$(in_it mainlib fingerprint)" != "$PRINT" ] && echo yes)" yes "that is another one"
PRINT="$(in_it mainlib fingerprint)"
docker compose down >/dev/null 2>&1; ok "$(pgrep -fc '^/usr/local/bin/mainlib ')" 0 "nothing keeps running after down"
sed -E '/- \/run\/(docker.sock|systemd|dbus):/d; /- \/home:/d' compose.yaml >"$FILE"
export COMPOSE_FILE="$FILE"
docker compose up -d --no-build --wait >/tmp/out 2>&1; ok $? 0 "starts again, with less access to the server"
ok "$(in_it mainlib fingerprint)" "$PRINT" "the certificate is kept"
ok "$(sign_in kim new-kim)" 200 "and the settings"
told '"containers":{"details":null,"metrics":[],"state":"absent"}' "without Docker's line there are no containers"
told '"services":{"details":null,"metrics":[],"state":"absent"}' "without systemd's lines there are no services"
has "$(get capabilities)" '"memory":{"details":{"total":' "and the readings are still there"
has "$(get dashboards)" '"name":"Overview"' "dashboards work without /home"
ok "$(in_it stat -c '%U %a' "/var/lib/mainlib-people/kim-$(id -u kim)")" "kim 700" "in a folder that only the person can read"

[ "$FAILED" = 0 ] || docker compose logs --tail 60
exit "$FAILED"
