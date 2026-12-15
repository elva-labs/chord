#!/usr/bin/env bash
# Runs a command while another keeps the machine busy, for CI's stress jobs.
#
#   scripts/under-load.sh <ready pattern> <load command> <command>
#
# The load command runs over and over in the background until the command
# ends. The command starts once the load's output matches the ready pattern,
# an extended regular expression, so it never runs on an idle machine. The
# exit status is the command's; the load's failures are reported as a
# warning and change nothing.
set -euo pipefail

ready=$1
load=$2
command=$3

log=$(mktemp)
# A session of its own, so the whole load, its children among them, ends
# with it.
setsid bash -c "while true; do $load; echo \"load run ended: \$?\"; done" > "$log" 2>&1 &
loader=$!

stop() {
  kill -- "-$loader" 2> /dev/null || true
  wait "$loader" 2> /dev/null || true
}
trap stop EXIT

# The load's output without the colour codes a terminal would read.
plain() {
  sed "s/$(printf '\033')\[[0-9;]*m//g" "$log"
}

waited=0
# grep reads the whole log: one that stopped at the match would end sed on
# a broken pipe, which pipefail takes as no match once the log is long.
until plain | grep -E -- "$ready" > /dev/null; do
  if ! kill -0 "$loader" 2> /dev/null || [ "$waited" -ge 600 ]; then
    echo "::error::The load never started:"
    plain
    exit 1
  fi
  sleep 1
  waited=$((waited + 1))
done
echo "The load is running; starting the command."

status=0
bash -c "$command" || status=$?

stop
trap - EXIT
runs=$(plain | grep -c '^load run ended' || true)
failed=$(plain | grep -c '^load run ended: [1-9]' || true)
echo "The load ran $runs time(s) to its end while the command ran, $failed of them failing."
if [ "$failed" -gt 0 ]; then
  echo "::warning::The load failed $failed time(s); its failures follow. They do not fail this job."
  plain | grep -E '^\s*(FAIL|TIMEOUT|SIGSEGV|SIGABRT)|FAIL |✗|×' | sort | uniq -c | head -50 || true
fi
exit "$status"
