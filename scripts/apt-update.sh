#!/usr/bin/env bash
# Runs apt-get update up to three times, waiting 20 and then 40 seconds between
# tries. An archive caught mid-sync serves an index that does not match its
# release file, and apt's own retries meet the same mismatch until the sync
# moves on. Run it after apt-fail-fast.sh.
set -euo pipefail

for wait in 20 40; do
  if sudo apt-get update; then
    exit 0
  fi
  echo "apt-get update failed, trying again in ${wait}s"
  sleep "$wait"
done

# The last try's exit status is the step's.
sudo apt-get update
