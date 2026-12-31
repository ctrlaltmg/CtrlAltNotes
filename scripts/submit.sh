#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# From a tested change to a merged one, for the maintainer.
#
#   scripts/submit.sh TEXT        commit (signed off), push this branch and open its pull request.
#                                 TEXT is a file: the first line is the title, the rest after an
#                                 empty line is the description.
#   scripts/submit.sh --merge     wait for the checks, merge, and go back to an up-to-date main
#                                 without the branch
#
# Commits every change in the working folder, and only if scripts/test.sh full passed for exactly
# that content. The git hooks check the same again before anything leaves this machine.
set -euo pipefail
from="$PWD"
cd "$(dirname "$0")/.."
. scripts/status.sh
die() { echo "submit: $*" >&2; exit 1; }
[ "$(git config core.hooksPath)" = .githooks ] || die "the git hooks are off: run scripts/bootstrap.sh --install"

branch="$(git rev-parse --abbrev-ref HEAD)"
case "$branch" in main | HEAD) die "switch to the change's own branch first" ;; esac

if [ "${1:-}" = --merge ]; then
  [ -z "$(git status --porcelain)" ] || die "uncommitted changes: commit or stash them first"
  # the pull request must be exactly what is here
  [ "$(gh pr view "$branch" --json headRefOid --jq .headRefOid)" = "$(git rev-parse HEAD)" ] ||
    die "the pull request is not at this commit: push first"
  # and contain everything on main, or what is merged was never tested together
  up_to_date() {
    git fetch -q origin main
    git merge-base --is-ancestor origin/main HEAD || die "main has moved on: rebase the branch and test it again"
  }
  up_to_date
  gh pr checks "$branch" --watch --fail-fast
  up_to_date # the wait is long enough for another change to land
  # --admin: a project with one maintainer has nobody else to approve; the checks above passed,
  # and GitHub's rules still refuse a merge without the required ones
  gh pr merge "$branch" --squash --admin --match-head-commit "$(git rev-parse HEAD)"
  git switch main
  git pull --ff-only
  git diff --quiet main "$branch" || die "main differs from $branch (another change was merged too?): the branch is kept"
  git branch -D "$branch"
  git push origin --delete "$branch" 2>/dev/null || true # GitHub may have deleted it already
  echo "merged; main is up to date"
  exit 0
fi

text="${1:-}"
case "$text" in "" | /*) ;; *) text="$from/$text" ;; esac
[ -f "$text" ] || die "usage: scripts/submit.sh TEXT-FILE | --merge"
title="$(head -1 "$text")"
[ -n "$title" ] && [ -z "$(sed -n 2p "$text")" ] || die "$text: a title, an empty line, then the description"
[ -z "$(git ls-files -co --exclude-standard -- "$text" 2>/dev/null)" ] || die "keep $text in .local/ or outside the repository"

git add -A
for check in gate browser; do
  passed "$check" "$(git write-tree)" || die "$check has not passed for this content: run scripts/test.sh full (nothing was committed)"
done
git diff --cached --stat
git diff --cached --quiet || git commit -s -F "$text"
git push -u origin "$branch"
if [ "$(gh pr view "$branch" --json state --jq .state 2>/dev/null)" = OPEN ]; then
  echo "added to the open pull request"
  exit 0
fi
tail -n +3 "$text" | gh pr create --base main --head "$branch" --title "$title" --body-file -
