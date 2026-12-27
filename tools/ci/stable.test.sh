#!/usr/bin/env bash
set -euo pipefail

stable_sh="$(cd "$(dirname "$0")" && pwd)/stable.sh"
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

# Build a history on master:
#   c1 (10d ago, passed)
#   c2 (8d ago, failed checks)
#   c3 (8d ago, passed)   <- eligible target at t=now (7d cutoff)
#   c4 (3d ago, passed)   <- too young; introduces a bug
#   c5 (2d ago, passed)   <- Fixes: c1 (in target) -> overtakes immediately
#   c6 (1d ago, passed)   <- Fixes: c5 (transitive) -> overtakes too
#   c7 (1d ago, passed)   <- Fixes: c4 (not in target) -> waits for c4
c1=$(commit_file a.txt "v1" "core: base")
c2=$(commit_file b.txt "bad" "core: broken")
c3=$(commit_file c.txt "v1" "core: feature")
c4=$(commit_file d.txt "buggy" "core: new feature")
c5=$(commit_file a.txt "v2" "$(printf 'core: fix base\n\nFixes: %s' "${c1:0:10}")")
c6=$(commit_file a.txt "v3" "$(printf 'core: refine fix\n\nFixes: %s' "$c5")")
c7=$(commit_file d.txt "fixed" "$(printf 'core: fix new feature\n\nFixes: %s' "${c4:0:12}")")

# Fixed clock: 2026-12-27T00:00:00Z = 1798329600
now=1798329600

cat >activity.json <<EOF
[
  {"after": "$c1", "timestamp": "2026-12-17T00:00:00Z", "activity_type": "push"},
  {"after": "$c2", "timestamp": "2026-12-19T00:00:00Z", "activity_type": "push"},
  {"after": "$c3", "timestamp": "2026-12-19T12:00:00Z", "activity_type": "push"},
  {"after": "$c4", "timestamp": "2026-12-24T00:00:00Z", "activity_type": "push"},
  {"after": "$c5", "timestamp": "2026-12-25T00:00:00Z", "activity_type": "push"},
  {"after": "$c6", "timestamp": "2026-12-26T00:00:00Z", "activity_type": "push"},
  {"after": "$c7", "timestamp": "2026-12-26T12:00:00Z", "activity_type": "push"}
]
EOF

printf '%s\n' "$c1" "$c3" "$c4" "$c5" "$c6" "$c7" >passing.txt

# 1. No eligible commit yet when now is too early.
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity.json --passing-file passing.txt \
  --now 1797638400 --out-dir out-early >/dev/null
assert_eq "early status" "$(jq -r .status out-early/result.json)" "no_target"
assert_eq "early changed" "$(jq -r .changed out-early/result.json)" "false"

# 2. Normal build: picks c3 (skips failed c2), overtakes c5 + transitive c6, waits on c7.
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity.json --passing-file passing.txt \
  --now "$now" --out-dir out-1 >/dev/null
assert_eq "run1 status" "$(jq -r .status out-1/result.json)" "ready"
assert_eq "run1 target" "$(jq -r .target out-1/result.json)" "$c3"
assert_eq "run1 backports" "$(jq -c .backports out-1/result.json)" "[\"$c5\",\"$c6\"]"
assert_eq "run1 has_bundle" "$(jq -r .has_bundle out-1/result.json)" "true"

# Fast-forward a local stable branch from the bundle and verify its contents.
head1=$(jq -r .head out-1/result.json)
git fetch -q out-1/candidate.bundle HEAD
assert_eq "run1 bundle head" "$(git rev-parse FETCH_HEAD)" "$head1"
git branch -f stable FETCH_HEAD
assert_eq "stable a.txt" "$(git show stable:a.txt)" "v3"
assert_eq "stable has no c4" "$(git cat-file -e stable:d.txt 2>/dev/null && echo yes || echo no)" "no"

# 3. Re-running with nothing new is a no-op (unchanged=false, no unnecessary force-push).
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity.json --passing-file passing.txt \
  --now "$now" --out-dir out-noop >/dev/null
assert_eq "noop status" "$(jq -r .status out-noop/result.json)" "unchanged"
assert_eq "noop changed" "$(jq -r .changed out-noop/result.json)" "false"

# 4. Four days later (2026-12-31): c4 enters target; c5/c6 stay backported, and c7 now overtakes with c4!
now_later=$((now + 4 * 86400))
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity.json --passing-file passing.txt \
  --now "$now_later" --out-dir out-2 >/dev/null
assert_eq "run2 status" "$(jq -r .status out-2/result.json)" "ready"
assert_eq "run2 target" "$(jq -r .target out-2/result.json)" "$c4"
assert_eq "run2 backports" "$(jq -c .backports out-2/result.json)" "[\"$c5\",\"$c6\",\"$c7\"]"

head2=$(jq -r .head out-2/result.json)
git fetch -q out-2/candidate.bundle HEAD
assert_eq "run2 bundle head" "$(git rev-parse FETCH_HEAD)" "$head2"
git branch -f stable FETCH_HEAD
assert_eq "run2 d.txt fixed" "$(git show stable:d.txt)" "fixed"

# 5. Ten days later (2027-01-06): c7 is in target; all previous backports are dropped!
now_all=$((now + 10 * 86400))
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity.json --passing-file passing.txt \
  --now "$now_all" --out-dir out-3 >/dev/null
assert_eq "run3 status" "$(jq -r .status out-3/result.json)" "ready"
assert_eq "run3 target" "$(jq -r .target out-3/result.json)" "$c7"
assert_eq "run3 head equals target" "$(jq -r .head out-3/result.json)" "$c7"
assert_eq "run3 backports empty" "$(jq -c .backports out-3/result.json)" "[]"
assert_eq "run3 dropped" "$(jq -c .dropped out-3/result.json)" "[\"$c5\",\"$c6\",\"$c7\"]"
assert_eq "run3 has_bundle false" "$(jq -r .has_bundle out-3/result.json)" "false"

# 6. Conflict reporting: cherry-picking an incompatible fix exits 3 and leaves stable intact.
git branch -f stable "$c1"
# c8 modifies c.txt (added in c3, absent in c1) and claims Fixes: c1.
c8=$(commit_file c.txt "v2" "$(printf 'core: edit c\n\nFixes: %s' "$c1")")
echo "$c8" >>passing.txt
jq --arg sha "$c8" '. + [{"after": $sha, "timestamp": "2026-12-26T20:00:00Z", "activity_type": "push"}]' \
  activity.json >activity-conflict.json

rc=0
bash "$stable_sh" prepare \
  --master-ref master --stable-ref stable \
  --activity activity-conflict.json --passing-file passing.txt \
  --now $((now - 2 * 86400)) --out-dir out-conflict >/dev/null 2>&1 || rc=$?
assert_eq "conflict exit code" "$rc" "3"
assert_eq "conflict status" "$(jq -r .status out-conflict/result.json)" "conflict"
assert_eq "conflict commit" "$(jq -r .conflict_commit out-conflict/result.json)" "$c8"
assert_eq "conflict report exists" "$([ -s out-conflict/conflict.md ] && echo yes || echo no)" "yes"
assert_eq "stable untouched after conflict" "$(git rev-parse stable)" "$c1"

# 7. Immutable next-tag numbering.
assert_eq "tag 1" "$(bash "$stable_sh" next-tag 2026-12-27)" "stable-2026-12-27"
git tag stable-2026-12-27 "$c1"
assert_eq "tag 2" "$(bash "$stable_sh" next-tag 2026-12-27)" "stable-2026-12-27-2"
git tag stable-2026-12-27-2 "$c1"
assert_eq "tag 3" "$(bash "$stable_sh" next-tag 2026-12-27)" "stable-2026-12-27-3"

[ "$failed" = 0 ]
echo "stable script ok"
