#!/usr/bin/env bash
# Points apt on a GitHub-hosted Ubuntu runner at Ubuntu's own archive, so no
# request depends on the runner cloud's mirror, which can stop answering and
# hold a step until it times out. Network timeouts and retries make a host
# that goes silent fail within minutes and try a transient failure again.
# Feeds other than Ubuntu's are set aside, so an outage of one cannot fail the
# update.
# Run it before the first apt-get update.
set -euo pipefail

if [ -f /etc/apt/apt-mirrors.txt ]; then
  printf '%s\tpriority:%s\n' \
    https://archive.ubuntu.com/ubuntu/ 1 \
    https://security.ubuntu.com/ubuntu/ 2 |
    sudo tee /etc/apt/apt-mirrors.txt > /dev/null
fi

# Sources that name the cloud mirror directly rather than through the list.
for file in /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
  [ -f "$file" ] || continue
  sudo sed -i -E 's#https?://(azure|[a-z0-9-]+\.ec2)\.archive\.ubuntu\.com#https://archive.ubuntu.com#g' "$file"
done

# The runner image also lists package feeds of other vendors. Every package
# these workflows install is Ubuntu's own, and one such feed refusing a request
# fails the whole update, so those lists are set aside.
for file in /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
  [ -f "$file" ] || continue
  if ! grep -qE 'ubuntu\.com|mirror\+file:' "$file"; then
    echo "setting aside $file"
    sudo mv "$file" "$file.disabled"
  fi
done

# apt reads apt.conf.d in filename order and the last value wins. The runner
# image sets these keys in zz-retries, so this name sorts after it.
sudo tee /etc/apt/apt.conf.d/zzz-network > /dev/null <<'CONF'
Acquire::http::Timeout "15";
Acquire::https::Timeout "15";
Acquire::Retries "3";
CONF

# The step log shows what apt goes on to use.
if [ -f /etc/apt/apt-mirrors.txt ]; then
  cat /etc/apt/apt-mirrors.txt
fi
apt-config dump | grep -E '^Acquire::(Retries|https?::Timeout)'
