#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Every check of the interface that needs no browser: scripts/test.sh fast, scripts/check.sh and CI
# all run this one script. Nothing is built.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/status.sh     # py3

./scripts/ui-safety.sh
for f in ui/*.js ui/lang/*.js; do node --check "$f"; done
# Types and imports: TypeScript reads the plain JavaScript and catches a name used but never
# imported, a misspelt property, a wrong argument. Only TypeScript itself, from the lockfile with
# its hash, with no install scripts.
if [ ! -x tools/ui-check/node_modules/.bin/tsc ]; then
  npm ci --prefix tools/ui-check --ignore-scripts --no-audit --no-fund >/dev/null
fi
tools/ui-check/node_modules/.bin/tsc -p tools/ui-check/tsconfig.json
# Every string goes through tr() and is in the translation template.
py3 scripts/ui-strings.py --check
