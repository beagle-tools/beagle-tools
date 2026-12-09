#!/bin/sh
# baseline/doctor-nightly: runs `beagle doctor` and speaks up when its
# problems change.
#
# A problem is a doctor line marked ⚠ or ✗. The last set is kept in
# $AGENTD_DB, so a warning you already know about is not announced every
# night; a new one, a fixed one, or the last one going away is.
set -eu

CTL=${AGENTD_CTL:-}
case "${CTL%% *}" in
    *beagle) BEAGLE=${CTL%% *} ;;
    *) BEAGLE=beagle ;;
esac

out=$("$BEAGLE" doctor 2>&1) || true
printf '%s\n' "$out" > "$AGENTD_DATA_DIR/doctor.txt"
problems=$(printf '%s\n' "$out" | grep -E '^(⚠|✗)' || true)
count=$(printf '%s' "$problems" | grep -c . || true)

sqlite3 "$AGENTD_DB" "CREATE TABLE IF NOT EXISTS last (id INTEGER PRIMARY KEY CHECK (id = 1), problems TEXT NOT NULL);"
before=$(sqlite3 "$AGENTD_DB" "SELECT problems FROM last WHERE id = 1;")
# Doctor's own text is quoted into SQL, so double any single quote.
quoted=$(printf '%s' "$problems" | sed "s/'/''/g")
sqlite3 "$AGENTD_DB" "INSERT OR REPLACE INTO last (id, problems) VALUES (1, '$quoted');"

echo "doctor-nightly: $count problem(s)"
if [ "$problems" = "$before" ]; then
    exit 0
fi

# A newline in a grep pattern makes one pattern per line. An empty pattern
# would match everything, so with nothing before every problem is new.
if [ -z "$before" ]; then
    new=$problems
else
    new=$(printf '%s\n' "$problems" | grep -vxF -e "$before" | grep . || true)
fi
if [ -n "$new" ]; then
    first=$(printf '%s\n' "$new" | head -1)
    n=$(printf '%s\n' "$new" | grep -c .)
    printf 'doctor: %s new problem(s): %s\n' "$n" "$first" > "$AGENTD_DATA_DIR/notify.txt"
    printf '%s\n' "$new" | sed 's/^/doctor-nightly: new: /'
elif [ "$count" = 0 ]; then
    echo "doctor: all clear" > "$AGENTD_DATA_DIR/notify.txt"
else
    echo "doctor: $count problem(s) left, some fixed" > "$AGENTD_DATA_DIR/notify.txt"
fi
