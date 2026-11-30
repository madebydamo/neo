# Checks alert-sync-merge.jq: merge app rule groups per uid, union journal
# units, leave Grafana reduce/threshold queries without an expr.
#
# Env: NEO_ALERT_MERGE_JQ  path to alert-sync-merge.jq
set -euo pipefail

merge_jq=${NEO_ALERT_MERGE_JQ:?}
fail=0
say() { printf '%s\n' "$*"; }
fail_at() {
  say "FAIL: $*"
  fail=1
}

# Grafana-shaped rule: query A (expr) + reduce B + threshold C.
rule_json() {
  jq -nc --arg uid "$1" --arg title "$2" --arg expr "$3" '{
    uid: $uid,
    title: $title,
    for: "0s",
    condition: "C",
    data: [
      {refId: "A", datasourceUid: "loki", model: {refId: "A", expr: $expr, queryType: "instant"}},
      {refId: "B", datasourceUid: "__expr__", model: {refId: "B", type: "reduce", expression: "A", reducer: "last"}},
      {refId: "C", datasourceUid: "__expr__", model: {refId: "C", type: "threshold", expression: "B"}}
    ],
    labels: {severity: "warning"},
    annotations: {summary: $title},
    isPaused: false
  }'
}

group_file() {
  local out=$1 name=$2
  shift 2
  printf '%s\n' "$@" | jq -s --arg name "$name" '{($name): {title: $name, rules: .}}' >"$out"
}

merge_files() {
  local desired='{}' f
  for f in "$@"; do
    desired=$(jq -c --slurpfile add "$f" -f "$merge_jq" <<<"$desired")
  done
  printf '%s' "$desired"
}

assert_json() {
  local name=$1 got=$2 want=$3
  if ! jq -ne --argjson a "$got" --argjson b "$want" '$a == $b' >/dev/null; then
    fail_at "$name
    got:  $got
    want: $want"
  fi
}

expr_of() {
  jq -c --arg g "$1" --arg u "$2" '.[$g].rules[] | select(.uid == $u) | .data[] | select(.refId == "A") | .model.expr' <<<"$3"
}

model_keys() {
  jq -c --arg g "$1" --arg u "$2" --arg r "$3" '
    .[$g].rules[] | select(.uid == $u) | .data[] | select(.refId == $r) | .model | keys
  ' <<<"$4"
}

# Same listing as alert-sync.sh: C-locale names, no blank filename when empty.
list_json() {
  local dir=$1
  local files
  shopt -s nullglob
  files=("$dir"/*.json)
  if ((${#files[@]} > 0)); then
    readarray -t files < <(printf '%s\n' "${files[@]}" | LC_ALL=C sort)
  fi
  if ((${#files[@]} > 0)); then
    printf '%s\n' "${files[@]}"
  fi
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

empty_list=$(list_json "$tmp")
assert_json "empty alerts dir lists nothing" "$(jq -cn --arg s "$empty_list" '$s')" '""'

mkdir -p "$tmp/order"
touch "$tmp/order/zeta.json" "$tmp/order/alpha.json"
assert_json "alert files in C-locale name order" "$(list_json "$tmp/order" | jq -Rsc 'split("\n") | map(select(length > 0) | split("/") | last)')" '["alpha.json","zeta.json"]'

errors() {
  local units=$1
  printf '{job="journal", unit=~"%s"} | json lvl="level" | lvl=~"(?i)(error|critical|fatal)"' "$units"
}

# Two machines, same uid, different unit lists (vbsg-kpi / virtual-tester).
brugg_expr=$(errors 'docker-a[.]service|docker-b[.]service|docker-c[.]service')
gossau_expr=$(errors 'docker-a[.]service|docker-b[.]service')
want_units='docker-a[.]service|docker-b[.]service|docker-c[.]service'
want_expr=$(errors "$want_units")

group_file "$tmp/brugg.json" vbsg-kpi "$(rule_json app-vbsg-kpi-errors 'errors' "$brugg_expr")"
group_file "$tmp/gossau.json" vbsg-kpi "$(rule_json app-vbsg-kpi-errors 'errors' "$gossau_expr")"

out=$(merge_files "$tmp/brugg.json" "$tmp/gossau.json")
assert_json "union units brugg+gossau" "$(expr_of vbsg-kpi app-vbsg-kpi-errors "$out")" "$(jq -cn --arg e "$want_expr" '$e')"
assert_json "B has no expr after a unit merge" "$(model_keys vbsg-kpi app-vbsg-kpi-errors B "$out")" '["expression","reducer","refId","type"]'
assert_json "C has no expr after a unit merge" "$(model_keys vbsg-kpi app-vbsg-kpi-errors C "$out")" '["expression","refId","type"]'

rev=$(merge_files "$tmp/gossau.json" "$tmp/brugg.json")
assert_json "union units gossau+brugg (order)" "$(expr_of vbsg-kpi app-vbsg-kpi-errors "$rev")" "$(jq -cn --arg e "$want_expr" '$e')"
assert_json "B has no expr after reverse merge" "$(model_keys vbsg-kpi app-vbsg-kpi-errors B "$rev")" '["expression","reducer","refId","type"]'
assert_json "merged groups are equal in both orders" "$(jq -c . <<<"$out")" "$(jq -c . <<<"$rev")"

# Identical rules: the JSON of B and C must stay as sent (no expr key).
group_file "$tmp/a.json" myapp "$(rule_json app-myapp-errors 'errors' "$(errors 'docker-x[.]service')")"
group_file "$tmp/b.json" myapp "$(rule_json app-myapp-errors 'errors' "$(errors 'docker-x[.]service')")"
same=$(merge_files "$tmp/a.json" "$tmp/b.json")
assert_json "identical B has no expr" "$(model_keys myapp app-myapp-errors B "$same")" '["expression","reducer","refId","type"]'
assert_json "identical C has no expr" "$(model_keys myapp app-myapp-errors C "$same")" '["expression","refId","type"]'

# A rule only the second machine sends is kept; one only the first sends is kept.
group_file "$tmp/left.json" vt \
  "$(rule_json app-vt-errors 'errors' "$(errors 'docker-brugg[.]service')")" \
  "$(rule_json app-vt-fresh 'fresh' 'up')"
group_file "$tmp/right.json" vt \
  "$(rule_json app-vt-errors 'errors' "$(errors 'docker-meilen[.]service')")" \
  "$(rule_json app-vt-silent 'silent' 'up == 0')"
both=$(merge_files "$tmp/left.json" "$tmp/right.json")
assert_json "uids of merged group" "$(jq -c '.vt.rules | map(.uid)' <<<"$both")" '["app-vt-errors","app-vt-fresh","app-vt-silent"]'
assert_json "errors units from both machines" "$(expr_of vt app-vt-errors "$both")" "$(jq -cn --arg e "$(errors 'docker-brugg[.]service|docker-meilen[.]service')" '$e')"
assert_json "B of errors still has no expr" "$(model_keys vt app-vt-errors B "$both")" '["expression","reducer","refId","type"]'

# A group only the second file has is added.
group_file "$tmp/only-a.json" one "$(rule_json app-one-x 'x' 'up')"
group_file "$tmp/only-b.json" two "$(rule_json app-two-y 'y' 'up')"
added=$(merge_files "$tmp/only-a.json" "$tmp/only-b.json")
assert_json "groups from both files" "$(jq -c 'keys' <<<"$added")" '["one","two"]'

# PromQL with no unit=~: first expr wins, B/C untouched.
group_file "$tmp/p1.json" p "$(rule_json app-p-job 'job' 'time() - neo_app_job_last_success_timestamp_seconds > 3600')"
group_file "$tmp/p2.json" p "$(rule_json app-p-job 'job' 'time() - neo_app_job_last_success_timestamp_seconds > 7200')"
prom=$(merge_files "$tmp/p1.json" "$tmp/p2.json")
assert_json "promql without units keeps the first expr" "$(expr_of p app-p-job "$prom")" '"time() - neo_app_job_last_success_timestamp_seconds > 3600"'
assert_json "promql B has no expr" "$(model_keys p app-p-job B "$prom")" '["expression","reducer","refId","type"]'

# Expr differs besides units: first text, union of units.
group_file "$tmp/t1.json" t "$(rule_json app-t-e 'e' "$(errors 'docker-a[.]service') extra")"
group_file "$tmp/t2.json" t "$(rule_json app-t-e 'e' "$(errors 'docker-b[.]service') other")"
text=$(merge_files "$tmp/t1.json" "$tmp/t2.json")
assert_json "first expr text, union units" "$(expr_of t app-t-e "$text")" "$(jq -cn --arg e "$(errors 'docker-a[.]service|docker-b[.]service') extra" '$e')"

if [ "$fail" -ne 0 ]; then
  exit 1
fi
say "ok"
