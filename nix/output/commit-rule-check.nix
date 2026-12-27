{
  perSystem = {pkgs, ...}: {
    checks.commit-rule =
      pkgs.runCommand "commit-rule" {
        nativeBuildInputs = [pkgs.git];
      } ''
        export HOME=$TMPDIR
        bash ${../../tools/ci}/commits.test.sh | tee $out
      '';
  };
}
