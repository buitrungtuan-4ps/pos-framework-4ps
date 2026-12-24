#!/usr/bin/env bash
# The browser-deps action's body; see action.yml for why it has these steps.
set -euo pipefail

cache="$HOME/.cache/browser-debs"
archives=/var/cache/apt/archives
mkdir -p "$cache"

restored=0
if compgen -G "$cache/*.deb" >/dev/null; then
  restored="$(find "$cache" -maxdepth 1 -name '*.deb' | wc -l)"
  sudo cp "$cache"/*.deb "$archives"/
fi
echo "restored ${restored} package files from the cache"

# apt retries a failed fetch and drops a connection that sends nothing for 30 s.
printf 'Acquire::Retries "3";\nAcquire::http::Timeout "30";\nAcquire::https::Timeout "30";\n' |
  sudo tee /etc/apt/apt.conf.d/80-browser-deps >/dev/null

# Fetch only: bounded, retried, and safe to kill.
fetch_only=/etc/apt/apt.conf.d/81-browser-deps-fetch-only
echo 'APT::Get::Download-Only "true";' | sudo tee "$fetch_only" >/dev/null
fetched=false
for attempt in 1 2 3; do
  start=$SECONDS
  if timeout 180 pnpm exec playwright install-deps chromium; then
    fetched=true
    echo "fetched on attempt ${attempt} in $((SECONDS - start)) s"
    break
  fi
  echo "::warning::fetching the browser's system libraries did not finish (attempt ${attempt}/3, $((SECONDS - start)) s)"
  # The runner's mirror list names a second mirror; prefer it from now on. A list in another shape
  # is left as it is.
  if [ "$attempt" -eq 1 ] && [ -f /etc/apt/apt-mirrors.txt ]; then
    sudo sed -i -e 's/priority:1$/priority:9/' -e 's/priority:2$/priority:1/' /etc/apt/apt-mirrors.txt
    cat /etc/apt/apt-mirrors.txt
  fi
done
sudo rm -f "$fetch_only"
if [ "$fetched" != true ]; then
  echo "::error::the browser's system libraries could not be fetched in three attempts"
  exit 1
fi

# The install itself, from the files now on disk.
start=$SECONDS
pnpm exec playwright install-deps chromium
echo "installed in $((SECONDS - start)) s"

# What this run has, for the next one. The cache saves it when the job succeeds.
find "$archives" -maxdepth 1 -name '*.deb' -exec cp -u {} "$cache"/ \;
echo "cache holds $(find "$cache" -maxdepth 1 -name '*.deb' | wc -l) package files"
