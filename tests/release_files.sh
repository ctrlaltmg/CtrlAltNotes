#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# scripts/release-files.sh: takes each platform's own files and refuses everything else.
set -euo pipefail
cd "$(dirname "$0")/.."
t="$(mktemp -d)"
trap 'rm -rf "${t:?}"' EXIT
n=0
ok() { n=$((n + 1)); echo "ok - $1"; }
bad() { echo "FAILED: $1"; exit 1; }
v=CtrlAltNotes_0.1.0-alpha.99

put() { mkdir -p "$t/in/$1"; for f in "${@:2}"; do echo "$1 $f" > "$t/in/$1/$f"; done; }
fresh() {
  rm -rf "${t:?}/in"
  put dist-macos-universal "${v}_universal.dmg" "${v}_universal.app.tar.gz"
  put dist-windows-x64 "${v}_x64-setup.exe"
  put dist-linux-x64 "${v}_amd64.deb" CtrlAltNotes-0.1.0-alpha.99-1.x86_64.rpm "${v}_amd64.AppImage"
  put dist-android "${v}_android.apk" android-signing-certificate-sha256.txt
}
gather() { rm -rf "${t:?}/dist"; scripts/release-files.sh "$t/in" "$t/dist" v0.1.0-alpha.99 > "$t/out" 2>&1; }
refuses() { # what, expected message
  if gather; then bad "accepted: $1"; fi
  grep -q "$2" "$t/out" || { cat "$t/out"; bad "refused for another reason: $1"; }
  ok "refuses $1"
}

fresh; gather || { cat "$t/out"; bad "a complete release was refused"; }
[ "$(find "$t/dist" -type f | wc -l)" -eq 8 ] || bad "files are missing"
ok "takes every platform's files"
put dist-update-signatures "${v}_universal.app.tar.gz.sig" "${v}_x64-setup.exe.sig" "${v}_amd64.AppImage.sig" "${v}_android.apk.sig"
gather || { cat "$t/out"; bad "the signatures were refused"; }
ok "takes the update signatures"
put dist-sbom sbom-ctrlaltnotes-desktop.cdx.json sbom-ctrlaltnotes-core.cdx.json
gather || { cat "$t/out"; bad "the component lists were refused"; }
ok "takes the component lists"
fresh; rm -r "$t/in/dist-android" "$t/in/dist-macos-universal/${v}_universal.app.tar.gz"
gather || { cat "$t/out"; bad "a release without Android and updates was refused"; }
ok "takes a release without Android and updates"

fresh; put dist-linux-x64 "${v}_universal.app.tar.gz"; refuses "another platform's file" "dist-linux-x64: unexpected file"
fresh; put dist-linux-x64 "${v}_amd64.AppImage.sig"; refuses "a signature from a build" "unexpected file"
fresh; put dist-linux-x64 .hidden; refuses "a hidden file" "unexpected file .hidden"
fresh; put dist-sbom sbom-ctrlaltnotes-desktop.cdx.json "${v}_x64-setup.exe"; refuses "an installer from the component list job" "dist-sbom: unexpected file"
fresh; put dist-extra "${v}_x64-setup.exe"; refuses "an artifact it does not know" "unexpected artifact dist-extra"
fresh; rm "$t/in/dist-linux-x64/${v}_amd64.deb"; refuses "a missing package" "no file ${v}_amd64.deb"
fresh; rm -r "$t/in/dist-windows-x64"; refuses "a missing platform" "nothing from dist-windows-x64"
fresh; ln -sf /etc/hosts "$t/in/dist-windows-x64/${v}_x64-setup.exe"; refuses "a link in place of a file" "not a plain file"
echo "$n release file checks passed"
