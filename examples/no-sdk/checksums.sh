#!/bin/sh
# POSIX sh. The host may lend a private writable FD 3; stdout is the task result.
set -eu
report=0
if [ "${1:-}" = --report-fd3 ]; then report=1; shift; fi
trim() {
    value=${1#"${1%%[![:space:]]*}"}; printf '%s' "${value%"${value##*[![:space:]]}"}"
}
disable=$(trim "${AGENT_BUDDY_DISABLE:-}")
[ -n "$disable" ] || disable=$(trim "${DCC_BUDDY_DISABLE:-}")
case $disable in 1|[Tt][Rr][Uu][Ee]|[Yy][Ee][Ss]|[Oo][Nn]) report=0;; esac
input=${1:-"$(dirname "$0")/sample.ean13"}

send_status() {
    [ "$report" -eq 1 ] || return 0
    progress=''; [ "$1" != done ] || progress=',"progress":1'
    # Only fixed statuses and a local integer count enter the wire frame.
    # Isolate redirection errors and SIGPIPE from the business task.
    (trap '' PIPE; printf '{"cmd":"emit","protocol_version":2,"event":{"type":"status","session":"ean13","status":"%s","detail":"%d records checked"%s}}\n' "$1" "$checked" "$progress" >&3) 2>/dev/null || report=0
}

valid_ean() {
    rest=$1; sum=0; weight=1
    [ "${#rest}" -eq 13 ] || return 1
    case $rest in *[!0123456789]*) return 1;; esac
    while [ -n "$rest" ]; do
        tail=${rest#?}; digit=${rest%"$tail"}
        sum=$((sum + digit * weight)); weight=$((4 - weight)); rest=$tail
    done
    [ $((sum % 10)) -eq 0 ]
}
checked=0; valid=0
if [ ! -f "$input" ] || [ ! -r "$input" ]; then
    send_status failed
    printf '%s\n' 'Cannot open input file' >&2; exit 1
fi
while IFS= read -r line || [ -n "$line" ]; do
    if valid_ean "$line"; then valid=$((valid + 1)); fi
    checked=$((checked + 1)); if [ "$checked" -eq 2 ]; then send_status busy; fi
done < "$input"
send_status done
printf 'checked=%d valid=%d invalid=%d\n' "$checked" "$valid" "$((checked - valid))"
