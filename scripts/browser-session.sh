#!/bin/bash
# Starts one headed Chromium on a private Xvfb display. chrome-runtime.py runs
# this as the browser user and owns the whole process tree.
set -euo pipefail

profile_dir="${BROWSER_PROFILE_DIR:?}"
window_size="${BROWSER_WINDOW_SIZE:-1366x768}"
if ! [[ "$window_size" =~ ^[1-9][0-9]{2,3}x[1-9][0-9]{2,3}$ ]]; then
  echo "BROWSER_WINDOW_SIZE must look like 1366x768" >&2
  exit 1
fi
width="${window_size%x*}"
height="${window_size#*x}"

display_number=99
export DISPLAY=":$display_number"
rm -f -- "/tmp/.X${display_number}-lock" "/tmp/.X11-unix/X${display_number}"

Xvfb "$DISPLAY" -screen 0 "${width}x${height}x24" -nolisten tcp -noreset &
xvfb_pid=$!
chromium_pid=""
cleanup() {
  [ -n "$chromium_pid" ] && kill "$chromium_pid" 2>/dev/null || true
  kill "$xvfb_pid" 2>/dev/null || true
}
trap cleanup EXIT
trap 'exit 143' TERM INT

for _ in $(seq 1 50); do
  [ -S "/tmp/.X11-unix/X${display_number}" ] && break
  sleep 0.1
done
[ -S "/tmp/.X11-unix/X${display_number}" ] || { echo "Xvfb did not start" >&2; exit 1; }

# A killed browser leaves "Restore pages?" state behind; the login tab is
# created by the server, so start clean.
preferences="$profile_dir/Default/Preferences"
if [ -f "$preferences" ]; then
  sed -i 's/"exited_cleanly":false/"exited_cleanly":true/; s/"exit_type":"Crashed"/"exit_type":"None"/' "$preferences"
fi

# --password-store=basic and --no-sandbox match the previous Kasm wrapper:
# the stored profile encrypts cookies with the basic store.
chromium \
  --password-store=basic \
  --no-sandbox \
  --no-first-run \
  --no-default-browser-check \
  --disable-dev-shm-usage \
  --disable-gpu \
  --simulate-outdated-no-au='Tue, 31 Dec 2099 23:59:59 GMT' \
  --window-position=0,0 \
  --window-size="${width},${height}" \
  --remote-debugging-address=127.0.0.1 \
  --remote-debugging-port=9222 \
  --user-data-dir="$profile_dir" \
  --lang=ko-KR \
  --accept-lang=ko-KR,ko,en-US,en \
  about:blank &
chromium_pid=$!
wait "$chromium_pid"
