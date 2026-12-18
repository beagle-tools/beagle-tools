#!/bin/sh
# pr-review: which review guides apply to a PR.
#
#   sh pr-guides.sh <owner/repo> <files.txt> <guides dir>
#
# Prints the path of every `*.md` in the guides dir whose frontmatter
# matches: `repos` (globs on owner/repo) and `files` (globs on the changed
# paths, one per line in files.txt). A guide matches when its repo matches
# one of `repos` AND one changed file matches one of `files`; a key it
# leaves out matches anything. Frontmatter is TOML between `+++` lines or
# YAML between `---` lines, lists inline (`["a", "b"]`) or as YAML `- a`
# items. In a glob `*` also crosses `/`, and a leading `**/` also matches
# at the top level (`**/*.tf` matches `main.tf`). A missing dir prints
# nothing.
set -eu

repo=${1:?usage: pr-guides.sh <owner/repo> <files.txt> <guides dir>}
files=${2:?usage: pr-guides.sh <owner/repo> <files.txt> <guides dir>}
dir=${3:?usage: pr-guides.sh <owner/repo> <files.txt> <guides dir>}
[ -d "$dir" ] || exit 0

# "<key>\t<glob>" for every repos/files entry in a guide's frontmatter.
keys() {
    awk '
        function emit(key, s,   n, parts, i, v) {
            sub(/[ \t]*#.*$/, "", s)
            gsub(/^[ \t]*\[|\][ \t]*$/, "", s)
            n = split(s, parts, ",")
            for (i = 1; i <= n; i++) {
                v = parts[i]
                gsub(/^[ \t"\047]+|[ \t"\047]+$/, "", v)
                if (v != "") print key "\t" v
            }
        }
        { sub(/\r$/, "") }
        NR == 1 { if ($0 == "+++" || $0 == "---") { fence = $0; next } exit }
        $0 == fence { exit }
        /^[ \t]*(repos|files)[ \t]*[=:]/ {
            key = $0; sub(/^[ \t]*/, "", key); sub(/[ \t]*[=:].*$/, "", key)
            rest = $0; sub(/^[^=:]*[=:][ \t]*/, "", rest)
            if (rest == "") { list = key; next }
            emit(key, rest); list = ""; next
        }
        list != "" && /^[ \t]*-[ \t]/ { item = $0; sub(/^[ \t]*-[ \t]*/, "", item); emit(list, item); next }
        { list = "" }
    ' "$1"
}

# Whether glob $1 matches $2.
matches() {
    # shellcheck disable=SC2254 # the glob is meant to match
    case "$2" in $1) return 0 ;; esac
    case "$1" in
        '**/'*)
            # shellcheck disable=SC2254
            case "$2" in ${1#\*\*/}) return 0 ;; esac ;;
    esac
    return 1
}

# Whether any glob for key $2 (in the keys text $1) matches any line of $3.
any_match() {
    globs=$(printf '%s\n' "$1" | sed -n "s/^$2	//p")
    [ -n "$globs" ] || return 0
    for glob in $globs; do
        for value in $3; do
            matches "$glob" "$value" && return 0
        done
    done
    return 1
}

changed=$(cat "$files")
for guide in "$dir"/*.md; do
    [ -f "$guide" ] || continue
    k=$(keys "$guide")
    (
        set -f
        IFS='
'
        any_match "$k" repos "$repo" && any_match "$k" files "$changed"
    ) && printf '%s\n' "$guide"
done
exit 0
