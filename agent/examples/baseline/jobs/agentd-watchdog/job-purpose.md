# baseline/agentd-watchdog

Says so when an agentd job keeps failing. A job is broken when its last
`WATCHDOG_FAILS` (default 3) finished runs all failed or timed out. Each
breakage is announced once, and again when the job recovers, so a job that
hangs for days is one alert, not one per run.

## How it starts

Every 15 minutes (cron, UTC). Manual: `beagle agent -j agentd-watchdog`. No
params. Env: `WATCHDOG_FAILS`, `WATCHDOG_STATE_DB` (default: agentd's
`state.db`).

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `agentd-watchdog` | script (`scripts/agentd-watchdog.sh`) | agentd's `state.db` (read only) | `$AGENTD_DB` (`announced`), `notify.txt` | — |

A new breakage fails the run on purpose: a failed run is what reaches the
macOS banner and the phone push. A recovery writes `notify.txt` and succeeds.

## Where things live

- Manifest and script: `agent/examples/baseline/agentd-watchdog.yaml`,
  `scripts/agentd-watchdog.sh`.
- Store: `${AGENTD_STATE_DIR:-~/.local/state/agentd}/state.db`.
- What it already announced: the job's `$AGENTD_DB`, table `announced`.

## Known failure modes

- `sqlite3` missing → **Human-only**: install it (macOS ships it).
- Failing on purpose → the jobs it names are broken; start from
  `beagle agent errors`. **Not a watchdog bug.**

## Rules a repair must keep

- Never count its own runs.
- Announce each breakage once; only a recovery clears it.
- Read the store only; the daemon is its single writer.

## Verify a fix

`sh -n scripts/agentd-watchdog.sh`, `cargo test -p agent-core baseline`,
then `beagle agent -j agentd-watchdog` and read its log.
