# Merge of app alert groups (alert-sync-merge.jq): per rule uid, union of
# journal units, Grafana reduce/threshold queries left without expr.
{...}: {
  perSystem = {pkgs, ...}: {
    checks.alert-sync-merge =
      pkgs.runCommand "alert-sync-merge" {
        nativeBuildInputs = [pkgs.bash pkgs.jq pkgs.coreutils];
      } ''
        export NEO_ALERT_MERGE_JQ=${./alert-sync-merge.jq}
        bash ${./alert-sync-merge-test.sh}
        touch "$out"
      '';
  };
}
