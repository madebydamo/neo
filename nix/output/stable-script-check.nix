{
  perSystem = {pkgs, ...}: {
    checks.stable-script =
      pkgs.runCommand "stable-script" {
        nativeBuildInputs = [pkgs.git pkgs.jq];
      } ''
        export HOME=$TMPDIR
        bash ${../../tools/ci}/stable.test.sh | tee $out
      '';
  };
}
