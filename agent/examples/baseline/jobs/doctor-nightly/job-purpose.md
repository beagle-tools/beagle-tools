# baseline/doctor-nightly

Runs `beagle doctor` every morning and speaks up only when its problems
(lines marked ⚠ or ✗) change: a new one, a fixed one, or all clear. A
warning you already know about is not announced again.

## How it starts

Daily at 09:00 local time. Manual: `beagle agent -j doctor-nightly`. No
params.

## Steps

| step | runner | reads | writes | triggers next |
|---|---|---|---|---|
| `doctor-nightly` | script (`scripts/doctor-nightly.sh`) | `beagle doctor` | `doctor.txt` (full output), `$AGENTD_DB` (`last`), `notify.txt` | — |

## Where things live

- Manifest and script: `agent/examples/baseline/doctor-nightly.yaml`,
  `scripts/doctor-nightly.sh`.
- The last set of problems: the job's `$AGENTD_DB`, table `last`.

## Known failure modes

- `beagle` not found → `$AGENTD_CTL` is not `beagle` and `beagle` is not on
  PATH. **Human-only**: install `beagle`.

## Rules a repair must keep

- Never fix what doctor reports; only announce it.
- Announce changes, not the same problems every day.

## Verify a fix

`sh -n scripts/doctor-nightly.sh`, `cargo test -p agent-core baseline`,
then `beagle agent -j doctor-nightly` and read `doctor.txt` in its data dir.
