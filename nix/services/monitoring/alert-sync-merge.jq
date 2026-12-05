# Merge one agent's app alert groups ($add[0]) into the groups seen (.): per rule uid the first rule, with the union of
# both unit=~ matchers; model.expr only where both sides have one (reduce/threshold B, C have none). Sorted by uid.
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
