#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Gather a release's files from the build jobs' artifacts, each in a folder of its own, into dist.
#
#   scripts/release-files.sh downloads dist v0.1.0-alpha.8
#
# Each job may only hand over its own platform's files, by exact name: anything else stops the
# release. So a compromised build of one platform cannot replace the files of another.
set -euo pipefail

fail() { echo "::error::$1"; exit 1; }
[ $# -eq 3 ] || fail "usage: scripts/release-files.sh <downloads> <dist> <tag>"
from="$1" dist="$2" tag="$3"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "not a version tag: $tag"
v="${tag#v}"
mac="CtrlAltNotes_${v}_universal.app.tar.gz" windows="CtrlAltNotes_${v}_x64-setup.exe"
appimage="CtrlAltNotes_${v}_amd64.AppImage" apk="CtrlAltNotes_${v}_android.apk"

[ -d "$from" ] || fail "no folder $from"
[ ! -e "$dist" ] || fail "$dist exists already"
mkdir -p "$dist"
shopt -s nullglob dotglob

for folder in "$from"/*; do
  job="$(basename "$folder")"
  case "$job" in
    dist-macos-universal) required=("CtrlAltNotes_${v}_universal.dmg") optional=("$mac") ;;    # only with updates
    dist-windows-x64) required=("$windows") optional=() ;;
    dist-linux-x64) required=("CtrlAltNotes_${v}_amd64.deb" "CtrlAltNotes-${v}-1.x86_64.rpm" "$appimage") optional=() ;;
    dist-android) required=("$apk" android-signing-certificate-sha256.txt) optional=() ;;
    dist-update-signatures) required=("$mac.sig" "$windows.sig" "$appimage.sig") optional=("$apk.sig") ;;
    dist-sbom) required=(sbom-ctrlaltnotes-desktop.cdx.json) optional=() ;;    # and one for each crate
    *) fail "unexpected artifact $job" ;;
  esac
  for name in "${required[@]}"; do [ -e "$folder/$name" ] || fail "$job: no file $name"; done
  for f in "$folder"/*; do
    name="$(basename "$f")" known=false
    for k in "${required[@]}" ${optional[@]+"${optional[@]}"}; do [ "$name" != "$k" ] || known=true; done
    [[ "$job" != dist-sbom || ! "$name" =~ ^sbom-[a-z-]+\.cdx\.json$ ]] || known=true
    [ "$known" = true ] || fail "$job: unexpected file $name"
    { [ -f "$f" ] && [ ! -L "$f" ]; } || fail "$job: $name is not a plain file"
    cp "$f" "$dist/$name"
  done
done
for job in dist-macos-universal dist-windows-x64 dist-linux-x64; do
  [ -d "$from/$job" ] || fail "nothing from $job"
done
ls -la "$dist"
