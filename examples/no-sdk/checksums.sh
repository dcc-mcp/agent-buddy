#!/bin/sh
# POSIX sh. curl is optional; the checksum job never needs the network.
set -eu
input=${1:-"$(dirname "$0")/sample.ean13"}
base=${AGENT_BUDDY_HTTP_URL:-}; base=${base%/}
request() { curl -q -gs --noproxy '127.0.0.1,::1' --max-time 1 --max-filesize 8192 "$@"; }

probe() {
    case ${AGENT_BUDDY_DISABLE:-} in 1|[Tt][Rr][Uu][Ee]|[Yy][Ee][Ss]) return 1;; esac
    case $base in http://127.0.0.1:*|'http://[::1]:'*) port=${base##*:};; *) return 1;; esac
    # Reject userinfo, paths, extra colons, etc. before making any request.
    case $base in "http://127.0.0.1:$port"|"http://[::1]:$port") ;; *) return 1;; esac
    case $port in ''|0*|*[!0-9]*|??????*) return 1;; esac
    [ "$port" -le 65535 ] && command -v curl >/dev/null 2>&1 || return 1
    health=$(request -w '%{http_code}' "$base/v1/health") || return 1
    # Recognize this daemon's compact v1 health response (not a general JSON parser).
    case $health in '{'*'}200') ;; *) return 1;; esac
    case $health in *'"service":"agent-buddy"'*) ;; *) return 1;; esac
    case $health in *'"ok":true,'*|*'"ok":true}'*) ;; *) return 1;; esac
    case $health in *'"protocol_version":1,'*|*'"protocol_version":1}'*) ;; *) return 1;; esac
    printf '%s\n' "$health" | grep -Eq '"event_types":\[("[a-z_]+",)*"progress"(,"[a-z_]+")*\]'
}
probe || base=''

progress() {
    [ -n "$base" ] || return 0
    total=''; if [ "$2" = succeeded ]; then total=",\"total\":$1"; fi
    # Only integer counters and a fixed status from this script are interpolated.
    json="{\"type\":\"progress\",\"agent_id\":\"example-sh\",\"task_id\":\"ean13\",\"unit\":\"records\",\"completed\":$1,\"status\":\"$2\"$total}"
    ack=$(request -w '%{http_code}' -H 'Content-Type: application/json' -d "$json" "$base/v1/emit") &&
        [ "$ack" = '{"ok":true}200' ] || base='' # No further sends or retries.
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
while IFS= read -r line || [ -n "$line" ]; do
    if valid_ean "$line"; then valid=$((valid + 1)); fi
    checked=$((checked + 1)); if [ "$checked" -eq 2 ]; then progress "$checked" running; fi
done < "$input"
progress "$checked" succeeded
printf 'checked=%d valid=%d invalid=%d\n' "$checked" "$valid" "$((checked - valid))"
