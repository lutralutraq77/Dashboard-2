#!/usr/bin/env bash
# Whether the first address of the dashboard answers.
read -r at <<<"$(mainlib addresses)"
host="${at%:*}"
host="${host#[}"
exec 3<>"/dev/tcp/${host%]}/${at##*:}"
