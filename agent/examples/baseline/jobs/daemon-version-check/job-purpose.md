# baseline/daemon-version-check

Restarts agentd when the binary on disk is newer than the running daemon,
as after `brew upgrade` or `make install` without a restart. Until then the
daemon runs the old code, and its runs get the old shims.

## How it starts

Every 30 minutes (cron, UTC). Manual: `beagle agent -j daemon-version-check`.
No params. Env: `DAEMON_AUTO_RESTART=0` reports instead of restarting
(the run fails, so it reaches the banner and the phone).

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `daemon-version-check` | script (`scripts/daemon-version-check.sh`) | `agentd.heartbeat` (daemon pid), the binary behind `$AGENTD_CTL` | `notify.txt` | `$AGENTD_CTL daemon restart` |

## Where things live

- Manifest and script: `agent/examples/baseline/daemon-version-check.yaml`,
  `scripts/daemon-version-check.sh`.
- Heartbeat: `${AGENTD_STATE_DIR:-~/.local/state/agentd}/agentd.heartbeat`.

## Known failure modes

- `daemon restart` fails → the daemon is not under launchd (Linux, or
  never installed). **Human-only**: restart it by hand, or set
  `DAEMON_AUTO_RESTART=0`.
- Restarting every run → the binary's mtime keeps moving (a build loop).
  **Human-only**.

## Rules a repair must keep

- Restart only when the binary is newer than the daemon's start, so a
  restart can never loop.
- Never install or upgrade anything; only restart.

## Verify a fix

`sh -n scripts/daemon-version-check.sh`, `cargo test -p agent-core baseline`,
then `beagle agent -j daemon-version-check`.
