{
  perSystem = {pkgs, ...}: {
    checks.sync-dev-script =
      pkgs.runCommand "sync-dev-script" {
        nativeBuildInputs = [pkgs.git pkgs.jq];
      } ''
        export HOME=$TMPDIR
        bash ${../../tools/ci}/sync-dev.test.sh | tee $out
      '';
  };
}
