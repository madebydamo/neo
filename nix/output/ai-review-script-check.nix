{
  perSystem = {pkgs, ...}: {
    checks.ai-review-script =
      pkgs.runCommand "ai-review-script" {
        nativeBuildInputs = [pkgs.jq pkgs.gawk];
      } ''
        export HOME=$TMPDIR
        bash ${../../tools/ci}/ai-review.test.sh | tee $out
      '';
  };
}
