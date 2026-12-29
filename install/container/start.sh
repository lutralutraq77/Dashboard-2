#!/usr/bin/env bash
# The start of the container: settings and a certificate the first time, then every part.
set -euo pipefail
FILES=/usr/local/lib/mainlib
SETTINGS=/etc/mainlib

stop() { echo "Not started: $*" >&2; exit 1; }

[ -e /host/etc/passwd ] || stop "the server is not mounted at /host. compose.yaml has the line for it"
mainlib container accounts

if [ ! -e "$SETTINGS/config.yaml" ]; then
  USER_NAME="${MAINLIB_USER:-}"
  LISTEN="${MAINLIB_LISTEN:-}"
  [ -n "$USER_NAME" ] || stop "say who may sign in: put MAINLIB_USER=your Linux name in the file .env beside compose.yaml"
  id "$USER_NAME" >/dev/null 2>&1 || stop "the server has no Linux user called $USER_NAME"
  # The same as install.sh: an address that means "every address" takes the place of 127.0.0.1
  awk -v user="$USER_NAME" -v listen="$LISTEN" '
    $0 == "  - alex" { print "  - " user; next }
    $0 == "  - 127.0.0.1:8443" && listen != "" {
      if (listen != "0.0.0.0:8443" && listen != "[::]:8443" && listen != $2) print
      print "  - '\''" listen "'\''"; next
    }
    { print }' "$FILES/config.example.yaml" >"$SETTINGS/new.yaml"
  mainlib check-config --config "$SETTINGS/new.yaml" >/dev/null || stop "check MAINLIB_USER and MAINLIB_LISTEN"
  chgrp mainlib "$SETTINGS/new.yaml"
  chmod 0640 "$SETTINGS/new.yaml"
  mv "$SETTINGS/new.yaml" "$SETTINGS/config.yaml"
  echo "Made the settings. $USER_NAME may sign in."
fi
if [ ! -e "$SETTINGS/services.yaml" ]; then
  install -m 0644 "$FILES/services.example.yaml" "$SETTINGS/services.yaml"
fi
if ! { [ -s "$SETTINGS/tls/cert.pem" ] && [ -s "$SETTINGS/tls/key.pem" ]; }; then
  # A start that was cut off can leave one without the other
  rm -f "$SETTINGS/tls/cert.pem" "$SETTINGS/tls/key.pem"
  install -d -m 0750 "$SETTINGS/tls"
  NAME="$(uname -n)"
  mapfile -t LISTENS < <(mainlib addresses | sed 's/:[0-9]*$//; s/^\[//; s/\]$//' | grep -vxE '0\.0\.0\.0|::|127\.0\.0\.1|::1' || true)
  mainlib make-cert "$NAME" "$NAME.local" localhost 127.0.0.1 ::1 "${LISTENS[@]}"
  chmod 0640 "$SETTINGS/tls/key.pem"
  chmod 0644 "$SETTINGS/tls/cert.pem"
fi
# The number of this user can be another one after an update
chgrp -R mainlib "$SETTINGS/tls"
chgrp mainlib "$SETTINGS/config.yaml"
chmod 0755 "$SETTINGS"
chown -R mainlib:mainlib /var/lib/mainlib
install -d -o mainlib -g mainlib /run/mainlib
# sudo writes to the journal of the server, if that is mounted
[ ! -S /run/systemd/journal/dev-log ] || ln -sfn /run/systemd/journal/dev-log /dev/log

echo "The certificate has this SHA-256 fingerprint: $(mainlib fingerprint)"
exec mainlib container
