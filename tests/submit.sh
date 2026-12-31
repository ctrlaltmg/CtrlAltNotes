#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# scripts/submit.sh against a throwaway repository and a stand-in for GitHub's command line tool.
# Touches nothing outside its own temporary folder and never uses the network.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
t="$(mktemp -d)"; trap 'rm -rf "${t:?}"' EXIT
export GIT_CONFIG_GLOBAL="$t/gitconfig" GIT_CONFIG_SYSTEM=/dev/null LOG="$t/log" ORIGIN="$t/origin.git"
git config --global user.name test; git config --global user.email test@localhost; git config --global init.defaultBranch main
mkdir "$t/bin"
cat > "$t/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> "$LOG"
case "$1 $2" in
  "pr view") case "$*" in *headRefOid*) git rev-parse HEAD ;; *) ! grep -q "pr create" "$LOG" || echo OPEN ;; esac ;;
  "pr checks") [ -z "${MOVE:-}" ] || git -C "$ORIGIN" update-ref refs/heads/main "$MOVE"; exit "${CHECKS:-0}" ;;
  "pr create") cat >> "$LOG" ;;
  "pr merge") d="$(mktemp -d "${LOG%/*}/merge.XXXX")"; git clone -q "$ORIGIN" "$d"
    git -C "$d" merge -q --squash "origin/$3" >/dev/null; git -C "$d" commit -qm squashed; git -C "$d" push -q origin main ;;
esac
GH
chmod +x "$t/bin/gh"; export PATH="$t/bin:$PATH"

git init -q --bare "$ORIGIN"; git init -q "$t/work"; cd "$t/work"; git config core.hooksPath .githooks
mkdir scripts; cp "$here/scripts/submit.sh" "$here/scripts/status.sh" scripts/; echo .local/ > .gitignore; git add -A; git commit -qm first
git remote add origin "$ORIGIN"; git push -q -u origin main
printf 'A title\n\nWhat changed.\n' > "$t/text"

ok() { echo "ok - $1"; }
fail() { echo "FAILED - $1"; exit 1; }
tested() { (. scripts/status.sh; for c in gate browser; do record "$c" pass 0 ok; done); }
! scripts/submit.sh "$t/text" 2>/dev/null || fail "refuses to work on main"; ok "refuses to work on main"
git switch -qc feature; echo new > file
printf 'no blank line\nhere\n' > "$t/bad"
! scripts/submit.sh "$t/bad" 2>/dev/null || fail "refuses a text without a title line"; ok "refuses a text without a title line"
first="$(git rev-parse HEAD)"
! scripts/submit.sh "$t/text" >/dev/null 2>&1 && [ "$(git rev-parse HEAD)" = "$first" ] || fail "commits nothing untested"
ok "commits nothing untested"
cp "$t/text" text.md; tested
! scripts/submit.sh text.md >/dev/null 2>&1 && [ "$(git rev-parse HEAD)" = "$first" ] || fail "does not commit the text itself"
ok "does not commit the text itself"; rm text.md; tested
scripts/submit.sh "$t/text" >/dev/null 2>&1
git log -1 --format=%B | grep -q '^Signed-off-by: test' && [ "$(git log -1 --format=%s)" = "A title" ] || fail "commits signed off"
ok "commits signed off, with the title"
grep -q 'pr create .*--title A title' "$LOG" && grep -q '^What changed.$' "$LOG" || fail "opens the pull request"
ok "opens the pull request with the description"
echo more >> file; tested; (cd "$t" && work/scripts/submit.sh text >/dev/null 2>&1) || fail "adds to an open pull request"
[ "$(grep -c '^pr create' "$LOG")" = 1 ] || fail "adds to an open pull request"; ok "adds to an open pull request, from any folder"
was="$(git -C "$ORIGIN" rev-parse main)"      # someone else's change lands on main during the wait
other="$(git -C "$ORIGIN" commit-tree -p main -m other 'main^{tree}')"
! MOVE="$other" scripts/submit.sh --merge >/dev/null 2>&1 && ! grep -q '^pr merge' "$LOG" || fail "does not merge when main has moved on"
git -C "$ORIGIN" update-ref refs/heads/main "$was"; ok "does not merge when main has moved on"
! CHECKS=1 scripts/submit.sh --merge >/dev/null 2>&1 || fail "does not merge when a check fails"
! grep -q 'pr merge' "$LOG" || fail "does not merge when a check fails"; ok "does not merge when a check fails"
scripts/submit.sh --merge >/dev/null 2>&1
[ "$(git branch --show-current)" = main ] && [ -f file ] && [ "$(git branch -a | grep -c feature)" = 0 ] || fail "merges and tidies up"
ok "merges, returns to an up-to-date main and removes the branch"
echo "10 submit checks passed"
