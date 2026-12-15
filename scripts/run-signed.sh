#!/bin/sh
# Lanceur de cargo sur macOS (src-tauri/.cargo/config.toml) : signe le programme ad hoc avec
# l'entitlement de virtualisation, puis le lance avec ses arguments. Une signature ratée arrête
# tout : sans elle, la machine refuserait de démarrer avec une erreur moins claire.
set -e
if ! out=$(codesign --force --sign - --entitlements "$(dirname "$0")/../src-tauri/WillyAgent.entitlements" "$1" 2>&1); then
  echo "$out" >&2
  exit 1
fi
exec "$@"
