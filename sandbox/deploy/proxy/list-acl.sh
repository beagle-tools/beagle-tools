#!/bin/sh
# list-acl.sh for beagle sandbox proxies, from sandbox/deploy/proxy/.
# `beagle sandbox` writes it to the run folder as net/list-acl.sh, mounted
# read-only at /etc/squid/beagle/ with the lists it reads.
#
# squid runs it as an external ACL helper, one process per list:
#
#   list-acl.sh <list> <when-unreadable>    one host per line in,
#                                           OK (the list covers it) or ERR out
#   list-acl.sh <list> - <host>             one check: exit 0 covered, 1 not,
#                                           2 the list can't be read
#
# The list is read again for every host, so editing allow.txt or block.txt
# takes effect without `squid -k reconfigure`. A reconfigure throws away
# every access check still waiting on DNS (the private_dst ACL), and squid
# denies those requests: a live `net allow` used to 403 unrelated requests
# in flight (scout task 26).
#
# Rules are squid dstdomain rules: `api.github.com` is that host only,
# `.github.com` is github.com and every subdomain. `#` lines and blanks are
# skipped. <when-unreadable> is the answer when the list can't be read: ERR
# for the allowlist, OK for the blocklist, so both fail closed.

list=$1

# covered <host>: 0 if a rule in $list covers it, 1 if not, 2 if unreadable.
covered() {
    [ -r "$list" ] || return 2
    host=$(printf '%s' "$1" | tr 'A-Z' 'a-z')
    host=${host%.}
    while read -r rule _ || [ -n "$rule" ]; do
        case $rule in
        '' | '#'*) continue ;;
        .*)
            [ "$host" = "${rule#.}" ] && return 0
            case $host in *"$rule") return 0 ;; esac
            ;;
        *) [ "$host" = "$rule" ] && return 0 ;;
        esac
    done <"$list"
    return 1
}

if [ $# -ge 3 ]; then
    covered "$3"
    exit $?
fi

unreadable=${2:-ERR}
while read -r host _; do
    covered "$host"
    case $? in
    0) echo OK ;;
    1) echo ERR ;;
    *) echo "$unreadable" ;;
    esac
done
