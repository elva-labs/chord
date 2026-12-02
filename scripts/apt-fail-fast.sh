#!/usr/bin/env bash
# Gives apt network timeouts and retries, so a mirror that stops answering
# fails the step within minutes and a transient failure is tried again.
set -euo pipefail

sudo tee /etc/apt/apt.conf.d/99network > /dev/null <<'CONF'
Acquire::http::Timeout "30";
Acquire::https::Timeout "30";
Acquire::Retries "3";
CONF
