#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# scripts/sign-updates.sh with a throwaway key: signs what the feed needs, and refuses a wrong
# password, another key and a missing file. Needs minisign (Linux: apt-get install minisign).
set -euo pipefail
cd "$(dirname "$0")/.."
t="$(mktemp -d)"
trap 'rm -rf "${t:?}"' EXIT
n=0
ok() { n=$((n + 1)); echo "ok - $1"; }
bad() { echo "FAILED: $1"; exit 1; }

make_key() { # name
  printf 'throwaway\nthrowaway\n' | minisign -G -f -p "$t/$1.min.pub" -s "$t/$1.min" >/dev/null 2>&1
  base64 < "$t/$1.min" | tr -d '\n' > "$t/$1.key"
  base64 < "$t/$1.min.pub" | tr -d '\n' > "$t/$1.pub"
}
sign() { # key password [public-key]: without one, the key built into the app
  TAURI_SIGNING_PRIVATE_KEY="$(cat "$t/$1.key")" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$2" \
    scripts/sign-updates.sh "$t/dist" v0.1.0-alpha.99 ${3:+"$t/$3.pub"}
}
make_key one; make_key two
mkdir "$t/dist"
v=CtrlAltNotes_0.1.0-alpha.99
for f in universal.app.tar.gz x64-setup.exe amd64.AppImage android.apk; do echo "$f" > "$t/dist/${v}_$f"; done

if sign one wrong one > "$t/out"; then bad "a wrong password was accepted"; fi
grep -q 'is the password right' "$t/out" || bad "a wrong password does not say so"
ok "a wrong password stops the release"
if sign one throwaway two > "$t/out"; then bad "a key the app does not know was accepted"; fi
grep -q 'does not match the public key in the app' "$t/out" || bad "another key does not say so"
if sign one throwaway > "$t/out"; then bad "a throwaway key was accepted for the real app"; fi
grep -q 'does not match the public key in the app' "$t/out" || bad "the app's own public key was not read"
ok "a key that is not the app's stops the release"
[ -z "$(find "$t/dist" -name '*.sig')" ] || bad "a refused run left a signature"
ok "and neither leaves a signature behind"

sign one throwaway one > "$t/out" 2>&1
[ "$(ls "$t"/dist/*.sig | wc -l)" -eq 4 ] || bad "not every update file was signed"
if grep -q throwaway "$t/out"; then bad "the password is in the output"; fi
if grep -qF "$(cat "$t/one.key")" "$t/out"; then bad "the key is in the output"; fi
ok "every update file is signed"
"$(command -v python3)" scripts/update-feed.py "$t/dist" v0.1.0-alpha.99 ctrlaltmg/ctrlaltnotes > "$t/update.json"
grep -q '"android"' "$t/update.json" || bad "the feed does not take the signatures"
ok "and the update feed takes the signatures"

# a minisign that makes the old, not prehashed kind (-l), which the app refuses
rm "$t"/dist/*.sig; mkdir "$t/bin"
printf '#!/bin/sh\ncase "$1" in -S) exec %s "$@" -l ;; *) exec %s "$@" ;; esac\n' "$(command -v minisign)" "$(command -v minisign)" > "$t/bin/minisign"
chmod +x "$t/bin/minisign"
if PATH="$t/bin:$PATH" sign one throwaway one > "$t/out"; then bad "an old kind of signature was accepted"; fi
grep -q 'not a prehashed signature' "$t/out" || { cat "$t/out"; bad "an old kind of signature does not say so"; }
ok "a kind of signature the app refuses stops the release"

rm "$t/dist/${v}_android.apk"
sign one throwaway one >/dev/null
ok "a release without Android is signed too"
rm "$t"/dist/*.sig "$t/dist/${v}_x64-setup.exe"
if sign one throwaway one > "$t/out"; then bad "a missing installer was accepted"; fi
[ -z "$(find "$t/dist" -name '*.sig')" ] || bad "a signature was left without the installer"
ok "a missing installer stops the release"
echo "$n update signing checks passed"
