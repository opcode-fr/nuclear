#!/bin/bash
# Starts a "bare" Chromium (without Playwright) under Xvfb and drives bg-cdp.mjs. Throwaway.
# Usage: bg-cdp.sh <chrome> <url_base> <fg_s> <bg_s> [--freeze]
set -u
CHROME=$1; shift
PORT=$((9300 + RANDOM % 500))
PROF=$(mktemp -d /opt/n/tmp/prof.XXXX)
xvfb-run -a -s "-screen 0 1280x800x24" "$CHROME" --no-sandbox --no-first-run --no-default-browser-check \
  --user-data-dir="$PROF" --remote-debugging-port=$PORT about:blank > "$PROF.log" 2>&1 &
for _ in $(seq 1 30); do curl -s "http://127.0.0.1:$PORT/json/version" > /dev/null && break; sleep 1; done
node "$(dirname "$0")/bg-cdp.mjs" $PORT "$@"
pkill -f "remote-debugging-port=$PORT"
