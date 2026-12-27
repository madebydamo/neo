#!/usr/bin/env bash
set -euo pipefail

commits="$(cd "$(dirname "$0")" && pwd)/commits.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q .
git config user.name test
git config user.email test@example.com
git config core.hooksPath /dev/null
failed=0

expect() {
  local want=$1 text=$2 message=$3 out rc=0
  printf '%b' "$message" >message
  out=$(bash "$commits" --message message 2>&1) || rc=$?
  if [ "$rc" != "$want" ] || [[ $out != *"$text"* ]]; then
    echo "FAIL expected $want '$text' for: $message"
    echo "  got $rc: $out"
    failed=1
  fi
}

long=$(printf 'x%.0s' $(seq 96))
wide=$(printf 'ü%.0s' $(seq 95))

expect 0 "" "hermes: let NixOS allocate the uid/gid again\n"
expect 0 "" "cli(web): one argv test helper\n\nBody text.\n"
expect 0 "" "vikunja,ical-sync,security: shared token\n"
expect 0 "" "AGENTS.md: shorter\n"
expect 0 "" "docs: 10 → 20 apps: what changes\n"
expect 0 "" "web: $wide\n"
expect 0 "" "fixup! web: anything.\n"
expect 0 "" "web: a page\n# a comment.\n"
expect 0 "" "web: a page\n\nCo-authored-by: Claude Dupont <claude@example.com>\n"
expect 1 "change type" "feat: add mealie\n"
expect 1 "change type" "fix(vikunja): move db\n"
expect 1 "an area" "Add mealie\n"
expect 1 "an area" "hermes/fix: retry\n"
expect 1 "an area" "ops:incident\n"
expect 1 "emoji" "mealie: ✨ recipe manager\n"
expect 1 "emoji" "vikunja: :recycle: move db\n"
expect 1 "101 characters" "web: $long\n"
expect 1 "full stop" "web: a page.\n"
expect 1 "empty line" "web: a page\nmore text\n"
expect 1 "AI tool" "web: a page\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n"
expect 1 "AI tool" "web: a page\n\nClaude-Session: x\n"
rm message

commit() {
  git add -A
  git commit -q --allow-empty -m "$1"
}

range() {
  local want=$1 text=$2 out rc=0
  out=$(bash "$commits" "base..HEAD" 2>&1) || rc=$?
  if [ "$rc" != "$want" ] || [[ $out != *"$text"* ]]; then
    echo "FAIL range: expected $want '$text', got $rc: $out"
    failed=1
  fi
}

commit "Initial import"
git branch base
range 0 "0 commits ok"
commit "web: a page"
range 0 "1 commits ok"
echo x >settings.toml
commit "web: another page"
range 1 "adds a local file: settings.toml"
git reset -q --hard base
git checkout -q -b side
commit "web: side"
git checkout -q -
commit "web: main"
git merge -q --no-edit side
range 1 "merge commit"
git reset -q --hard base
commit "fixup! web: a page"
range 1 "1 of 1 commits"

[ "$failed" = 0 ]
echo "commit rule ok"
