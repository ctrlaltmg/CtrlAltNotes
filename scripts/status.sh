#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Sourced by the test scripts. Records each check's result in .local/status/<name>.json (git-ignored,
# never leaves this machine) for the push guard and the release check.
#
# "tree" identifies the exact content tested: the git tree of the working copy (tracked and new,
# non-ignored files). After a commit with no further edits it equals HEAD^{tree}, which is how the
# push guard knows the commit being pushed is the one that passed. Every pass is also kept as a line
# in .local/status/passed, so testing a second change does not forget that the first one passed.

# python3, or python where only that exists (Windows; its "python3" may be a Store stub)
py3() { if python3 -c "" >/dev/null 2>&1; then python3 "$@"; else python "$@"; fi; }

STATUS_DIR="${STATUS_DIR:-$(git rev-parse --show-toplevel)/.local/status}"

worktree_id() {
  local idx rc=0; idx="$(mktemp)"
  # a file git cannot read must not end in the id of other content
  GIT_INDEX_FILE="$idx" git read-tree HEAD && GIT_INDEX_FILE="$idx" git add -A &&
    GIT_INDEX_FILE="$idx" git write-tree || rc=1
  rm -f "$idx"
  return "$rc"
}

# record <name> <pass|fail> <seconds> <summary> [tree]
record() {
  mkdir -p "$STATUS_DIR"
  local tree="${5:-$(worktree_id)}"
  py3 - "$STATUS_DIR/$1.json" "$1" "$2" "$3" "$4" "$tree" "$(git rev-parse HEAD)" "$(git rev-parse --abbrev-ref HEAD)" <<'PY'
import json, sys, time, platform
path, name, result, secs, summary, tree, head, branch = sys.argv[1:9]
json.dump({"name": name, "result": result, "seconds": int(secs), "summary": summary[:300],
           "tree": tree, "head": head, "branch": branch, "finished": int(time.time()),
           "host": platform.system() + " " + platform.machine()}, open(path, "w"), indent=1)
PY
  if [ "$2" = pass ]; then echo "$1 $tree" >> "$STATUS_DIR/passed"; else forget "$1" "$tree"; forget release "$tree"; fi
}

# passed <name> <tree>: this check passed for exactly this content
passed() { grep -qxF "$1 $2" "$STATUS_DIR/passed" 2>/dev/null; }

# a later failure for the same content counts, not the earlier pass
forget() {
  [ -f "$STATUS_DIR/passed" ] || return 0
  local keep; keep="$(grep -vxF "$1 $2" "$STATUS_DIR/passed" || true)"
  printf '%s' "${keep:+$keep
}" > "$STATUS_DIR/passed"
}

# run_recorded <name> <command...>: runs the command, records pass/fail, duration and its last line
run_recorded() {
  local name="$1"; shift
  local start=$SECONDS log rc tree
  tree="$(worktree_id)" || { echo "$name: git cannot read every file here, so the result could not be recorded" >&2; return 1; }
  log="$(mktemp)"
  local had_e=0; case $- in *e*) had_e=1 ;; esac
  set +e; ( set -e; "$@" ) 2>&1 | tee "$log"; rc=${PIPESTATUS[0]}; [ "$had_e" = 1 ] && set -e
  if [ "$rc" = 0 ] && [ "$(worktree_id)" != "$tree" ]; then
    echo "$name: files changed while it ran, so this is no pass: run it again" | tee -a "$log"; rc=1
  fi
  record "$name" "$([ "$rc" = 0 ] && echo pass || echo fail)" "$((SECONDS - start))" \
    "$(grep -v '^\s*$' "$log" | tail -1)" "$tree"
  mkdir -p "$STATUS_DIR/logs"; cp "$log" "$STATUS_DIR/logs/$name.log"; rm -f "$log"
  return "$rc"
}
