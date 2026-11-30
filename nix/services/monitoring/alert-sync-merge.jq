# Merge one agent's app alert groups ($add[0]) into the groups already seen (.).
#
# Two machines that run the same app send the same group name and the same rule
# uids. Replacing the whole group with the later file rewrote it at every
# publish and Grafana reset the alert state of every rule in it.
#
# Per rule uid: keep the first rule, and if both LogQL/PromQL queries have
# exactly one unit=~"…", put the union of those units into that matcher. An
# app names its own containers, so the list differs per machine.
#
# Only rewrite model.expr when both sides already have one. Grafana's reduce
# and threshold queries (refId B, C) have no expr; writing an empty one there
# changes the model Grafana stored.
#
# Rules are sorted by uid so the group no longer depends on publish order.
def unit_captures:
  [scan("unit=~\"([^\"]*)\"") | .[0]];
def units:
  [unit_captures[] | split("|")] | add // [];
def with_units($u):
  sub("unit=~\"[^\"]*\""; "unit=~\"" + ($u | join("|")) + "\"");
def merge_expr($a; $b):
  ($a | unit_captures) as $ma
  | ($b | unit_captures) as $mb
  | if ($ma | length) == 1 and ($mb | length) == 1 then
      $a | with_units((($a | units) + ($b | units)) | unique)
    else $a
    end;
def merge_rule($a; $b):
  if $a == $b then $a
  else
    ($b.data // [] | map(select(.refId != null) | {key: .refId, value: .}) | from_entries) as $bd
    | $a
    | .data |= map(
        if ((.model.expr | type) == "string")
          and (($bd[.refId].model.expr | type) == "string")
        then .model.expr = merge_expr(.model.expr; $bd[.refId].model.expr)
        else . end)
  end;
def merge_group($a; $b):
  ($b.rules // [] | map({key: .uid, value: .}) | from_entries) as $new
  | ($a.rules // [] | map(.uid)) as $had
  | $a
  | .rules = (
      ($a.rules // [] | map(if $new[.uid] then merge_rule(.; $new[.uid]) else . end))
      + ($b.rules // [] | map(select(.uid as $u | ($had | index($u)) == null)))
      | sort_by(.uid));
reduce ($add[0] | to_entries[]) as $g (.;
  if .[$g.key] then .[$g.key] = merge_group(.[$g.key]; $g.value)
  else .[$g.key] = ($g.value | .rules = (.rules // [] | sort_by(.uid))) end)
