#!/bin/sh
# baseline/daemon-version-check: restarts agentd after an upgrade.
#
# `brew upgrade` (or `make install`) replaces the binary on disk, but the
# daemon keeps running the old one until it is restarted. Its runs then get
# the old shims and the old behavior, with nothing to say so. When the
# binary is newer than the running daemon, this restarts the daemon onto it
# (`DAEMON_AUTO_RESTART=0` only reports it). Restarting from a run is safe:
# runs live on in tmux, and the new daemon picks this one up.
set -eu

STATE_DIR=${AGENTD_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/agentd}
HEARTBEAT=${DAEMON_HEARTBEAT:-$STATE_DIR/agentd.heartbeat}
CTL=${AGENTD_CTL:-agentctl}
# The daemon's own binary is the first word of $AGENTD_CTL (`<beagle> agent`).
BIN=$(command -v "${CTL%% *}" || true)

if [ ! -f "$HEARTBEAT" ] || [ -z "$BIN" ]; then
    echo "daemon-version-check: no daemon heartbeat or binary to compare"
    exit 0
fi
pid=$(cut -d' ' -f1 "$HEARTBEAT")

# How long the daemon has run, from ps's etime ([[dd-]hh:]mm:ss).
etime=$(ps -o etime= -p "$pid" 2>/dev/null | tr -d ' ' || true)
if [ -z "$etime" ]; then
    echo "daemon-version-check: daemon pid $pid is not running"
    exit 0
fi
up=$(echo "$etime" | awk -F'[-:]' '{
    if (NF == 4) print $1*86400 + $2*3600 + $3*60 + $4;
    else if (NF == 3) print $1*3600 + $2*60 + $3;
    else print $1*60 + $2 }')
started=$(( $(date +%s) - up ))

real=$(readlink -f "$BIN" 2>/dev/null || echo "$BIN")
built=$(stat -c %Y "$real" 2>/dev/null || stat -f %m "$real")
version=$("$real" --version 2>/dev/null | head -1 || true)

# A minute of slack: an install that restarts the daemon itself writes the
# binary a moment before the daemon comes back up.
if [ "$built" -le $((started + 60)) ]; then
    echo "daemon-version-check: the daemon runs the installed binary ($version)"
    exit 0
fi

echo "daemon-version-check: $real ($version) is newer than the daemon (pid $pid, up ${etime})"
if [ "${DAEMON_AUTO_RESTART:-1}" = 0 ]; then
    echo "ERROR daemon-version-check: agentd runs an old binary — run: $CTL daemon restart" >&2
    printf 'agentd runs an old binary; restart it onto %s\n' "$version" > "$AGENTD_DATA_DIR/notify.txt"
    exit 1
fi
printf 'restarted agentd onto %s\n' "$version" > "$AGENTD_DATA_DIR/notify.txt"
# Unquoted on purpose: $CTL is a command plus its subcommand.
# shellcheck disable=SC2086
$CTL daemon restart
