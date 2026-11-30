#!/bin/bash
set -euo pipefail

profile_dir="${BROWSER_PROFILE_DIR:?}"
browser_user="${BROWSER_USER:?}"

mkdir -p "$profile_dir"
rm -f -- "${profile_dir:?}/SingletonLock" "${profile_dir:?}/SingletonSocket" "${profile_dir:?}/SingletonCookie"
chown -R "$browser_user:$browser_user" "/home/$browser_user"

exec python3 /scripts/chrome-runtime.py
