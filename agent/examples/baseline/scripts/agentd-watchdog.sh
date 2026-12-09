#!/bin/sh
# baseline/agentd-watchdog: says so when a job keeps failing.
#
# A job is broken when its last WATCHDOG_FAILS (default 3) finished runs all
# failed or timed out. Each broken job is announced once, when it breaks, and
# again when it recovers: $AGENTD_DB remembers which ones were announced.
# A new breakage fails this run on purpose, so it reaches the macOS banner
# and the phone push like any failed run. The watchdog never counts itself.
set -eu

STATE_DB=${WATCHDOG_STATE_DB:-${AGENTD_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/agentd}/state.db}
FAILS=${WATCHDOG_FAILS:-3}
case "$FAILS" in '' | *[!0-9]*) echo "agentd-watchdog: WATCHDOG_FAILS must be a number" >&2; exit 2 ;; esac

if [ ! -f "$STATE_DB" ]; then
    echo "agentd-watchdog: no agentd store at $STATE_DB"
    exit 0
fi

# Names come from the store, which only holds validated slugs, so they are
# safe to quote into SQL.
broken=$(sqlite3 "$STATE_DB" "
    WITH finished AS (
        SELECT project || '/' || agent AS job, state,
               row_number() OVER (PARTITION BY project, agent ORDER BY created_at DESC) AS n
        FROM runs
        WHERE state IN ('succeeded', 'failed', 'timedout')
          AND NOT (project = '${AGENTD_PROJECT:-}' AND agent = '${AGENTD_AGENT:-}'))
    SELECT job FROM finished WHERE n <= $FAILS
    GROUP BY job
    HAVING count(*) = $FAILS AND sum(state = 'succeeded') = 0
    ORDER BY job;")

sqlite3 "$AGENTD_DB" "CREATE TABLE IF NOT EXISTS announced (job TEXT PRIMARY KEY, since TEXT NOT NULL);"
known=$(sqlite3 "$AGENTD_DB" "SELECT job FROM announced ORDER BY job;")

new=""
for job in $broken; do
    case " $(echo $known) " in *" $job "*) continue ;; esac
    new="$new $job"
    sqlite3 "$AGENTD_DB" "INSERT INTO announced (job, since) VALUES ('$job', datetime('now'));"
done
recovered=""
for job in $known; do
    case " $(echo $broken) " in *" $job "*) continue ;; esac
    recovered="$recovered $job"
    sqlite3 "$AGENTD_DB" "DELETE FROM announced WHERE job = '$job';"
done
new=${new# }
recovered=${recovered# }

still=$(echo $broken | wc -w | tr -d ' ')
echo "agentd-watchdog: $still job(s) failing their last $FAILS runs${broken:+: $(echo $broken)}"

if [ -n "$new" ]; then
    for job in $new; do
        echo "ERROR agentd-watchdog: $job failed its last $FAILS runs — see: beagle agent errors" >&2
    done
    printf 'failing their last %s runs: %s\n' "$FAILS" "$(echo $new | sed 's/ /, /g')" \
        > "$AGENTD_DATA_DIR/notify.txt"
    exit 1
fi
if [ -n "$recovered" ]; then
    echo "agentd-watchdog: recovered: $recovered"
    printf 'recovered: %s\n' "$(echo $recovered | sed 's/ /, /g')" > "$AGENTD_DATA_DIR/notify.txt"
fi
