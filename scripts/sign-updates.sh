#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Sign the update files of a release (docs/technical/25-updates.md): <file>.sig next to each.
#
#   scripts/sign-updates.sh dist v0.1.0-alpha.8 [public key file]
#
# Runs in a job of its own in release.yml, where nothing is compiled and no build tool has run, so
# that only the runner image, GitHub's own actions, the system's minisign and this script are ever
# near the update key.
# The key (as `cargo tauri signer generate` writes it) and its password come from
# TAURI_SIGNING_PRIVATE_KEY and TAURI_SIGNING_PRIVATE_KEY_PASSWORD. Every signature is checked
# against the public key built into the app, so a wrong key fails here and not on people's devices.
set -euo pipefail
cd "$(dirname "$0")/.."

# keep the secrets out of the environment of every program started below
key="${TAURI_SIGNING_PRIVATE_KEY:-}" password="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD

fail() { echo "::error::$1"; exit 1; }
[ $# -ge 2 ] || fail "usage: scripts/sign-updates.sh <folder> <tag> [public key file]"
dist="$1" tag="$2"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "not a version tag: $tag"
[ -n "$key" ] || fail "the secret TAURI_SIGNING_PRIVATE_KEY is not set in the release environment"
command -v minisign >/dev/null || fail "minisign is not installed"
if [ $# -ge 3 ]; then
  public="$(cat "$3")"
else
  public="$(sed -n 's/^pub const PUBLIC_KEY: &str = "\(.*\)";$/\1/p' crates/update/src/lib.rs)"
fi
[ -n "$public" ] || fail "the app has no public update key"

work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
( umask 077; printf '%s' "$key" | base64 -d > "$work/key" ) || fail "the update key is not valid base64"
printf '%s' "$public" | base64 -d > "$work/key.pub"
unset key

files=("$dist/CtrlAltNotes_${tag#v}_universal.app.tar.gz" "$dist/CtrlAltNotes_${tag#v}_x64-setup.exe"
  "$dist/CtrlAltNotes_${tag#v}_amd64.AppImage")
apk="$dist/CtrlAltNotes_${tag#v}_android.apk"
[ ! -e "$apk" ] || files+=("$apk")       # no Android key, no APK

for f in "${files[@]}"; do [ -f "$f" ] || fail "no update file $f"; done    # all or nothing

for f in "${files[@]}"; do
  name="$(basename "$f")"
  # the app requires the signed comment to name the file, version included
  printf '%s\n' "$password" | minisign -S -s "$work/key" -m "$f" -x "$work/sig" \
    -c "signature of $name" -t "$(printf 'timestamp:%s\tfile:%s' "$(date +%s)" "$name")" >/dev/null 2>"$work/err" \
    || fail "could not sign $name: is the password right?"
  minisign -V -q -p "$work/key.pub" -m "$f" -x "$work/sig" >/dev/null 2>&1 \
    || fail "$name: the signature does not match the public key in the app"
  # "ED": the prehashed kind, the only one the app accepts
  [ "$(sed -n 2p "$work/sig" | base64 -d | head -c 2)" = ED ] || fail "$name: not a prehashed signature"
  base64 < "$work/sig" | tr -d '\n' > "$f.sig"
  rm "$work/sig"
  echo "signed $name"
done
