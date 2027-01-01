#!/usr/bin/env bash
set -euo pipefail

sync_sh="$(cd "$(dirname "$0")" && pwd)/sync-dev.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cd "$work"
git init -q --initial-branch=master .
git config user.name test
git config user.email test@example.com
git config core.hooksPath /dev/null

failed=0
assert_eq() {
  local label=$1 got=$2 want=$3
  if [ "$got" != "$want" ]; then
    echo "FAIL $label: got '$got', want '$want'" >&2
    failed=1
  fi
}

commit_file() {
  local file=$1 content=$2 msg=$3
  printf '%s\n' "$content" >"$file"
  git add "$file"
  git commit -q -m "$msg"
  git rev-parse HEAD
}

c1=$(commit_file a.txt "v1" "core: base")

# 1. Missing dev -> init at master.
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-init
assert_eq "init status" "$(jq -r .status out-init/result.json)" "ready"
assert_eq "init action" "$(jq -r .action out-init/result.json)" "init"
assert_eq "init head" "$(jq -r .head out-init/result.json)" "$c1"
git branch dev "$c1"

# 2. dev equals master -> unchanged.
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-same
assert_eq "same status" "$(jq -r .status out-same/result.json)" "unchanged"
assert_eq "same changed" "$(jq -r .changed out-same/result.json)" "false"

# 3. dev ahead of master -> unchanged (dev may carry additional commits).
git checkout -q dev
d1=$(commit_file dev-only.txt "exp1" "core: dev experiment")
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-ahead
assert_eq "ahead status" "$(jq -r .status out-ahead/result.json)" "unchanged"
assert_eq "ahead changed" "$(jq -r .changed out-ahead/result.json)" "false"
assert_eq "ahead head" "$(jq -r .head out-ahead/result.json)" "$d1"

# 4. master advances on a different file -> dev rebases cleanly on top of master!
git checkout -q master
c2=$(commit_file master-only.txt "m2" "core: master update")
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-rebase
assert_eq "rebase status" "$(jq -r .status out-rebase/result.json)" "ready"
assert_eq "rebase action" "$(jq -r .action out-rebase/result.json)" "rebased"
assert_eq "rebase has_bundle" "$(jq -r .has_bundle out-rebase/result.json)" "true"
assert_eq "rebase count" "$(jq -r '.rebased_commits | length' out-rebase/result.json)" "1"

new_dev=$(jq -r .head out-rebase/result.json)
git fetch -q out-rebase/candidate.bundle HEAD
assert_eq "rebase bundle head" "$(git rev-parse FETCH_HEAD)" "$new_dev"
git branch -f dev FETCH_HEAD
assert_eq "dev has master commit" "$(git merge-base --is-ancestor "$c2" dev && echo yes || echo no)" "yes"
assert_eq "dev keeps dev-only file" "$(git show dev:dev-only.txt)" "exp1"
assert_eq "dev has master-only file" "$(git show dev:master-only.txt)" "m2"
assert_eq "master stays without dev-only" "$(git cat-file -e master:dev-only.txt 2>/dev/null && echo yes || echo no)" "no"

# 5. Patch already cherry-picked onto master -> rebase drops duplicate cleanly, dev == master.
git checkout -q master
c3=$(commit_file dev-only.txt "exp1" "core: dev experiment")
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-dedup
assert_eq "dedup status" "$(jq -r .status out-dedup/result.json)" "ready"
assert_eq "dedup head == master" "$(jq -r .head out-dedup/result.json)" "$c3"
assert_eq "dedup has_bundle" "$(jq -r .has_bundle out-dedup/result.json)" "false"
git branch -f dev "$c3"

# 6. Strictly behind master -> fast-forward.
c4=$(commit_file b.txt "v2" "core: another master commit")
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-ff
assert_eq "ff status" "$(jq -r .status out-ff/result.json)" "ready"
assert_eq "ff action" "$(jq -r .action out-ff/result.json)" "fast-forward"
assert_eq "ff head" "$(jq -r .head out-ff/result.json)" "$c4"
git branch -f dev "$c4"

# 7. Real conflict -> exit 3, conflict.md written, dev untouched.
git checkout -q dev
d_conf=$(commit_file a.txt "dev-change" "core: dev change to a")
git checkout -q master
commit_file a.txt "master-change" "core: master change to a" >/dev/null
rc=0
bash "$sync_sh" --master-ref master --dev-ref dev --out-dir out-conflict || rc=$?
assert_eq "conflict rc" "$rc" "3"
assert_eq "conflict status" "$(jq -r .status out-conflict/result.json)" "conflict"
assert_eq "conflict md exists" "$([ -s out-conflict/conflict.md ] && echo yes || echo no)" "yes"
assert_eq "dev unchanged on conflict" "$(git rev-parse dev)" "$d_conf"

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "sync-dev script tests passed"
