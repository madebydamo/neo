# Builders for flake checks; import-tree skips `_` files:
#   check = import ../output/_check.nix {inherit lib;};
{lib}: {
  # One "FAIL <problem>" line each on stderr and exit 1; else `summary` into $out.
  problemsCheck = pkgs: name: summary: problems:
    pkgs.runCommand name {} ''
      ${lib.concatMapStrings (p: "echo ${lib.escapeShellArg "FAIL ${p}"} >&2\n") problems}
      ${lib.optionalString (problems != []) "exit 1"}
      echo ${lib.escapeShellArg summary} > $out
    '';

  # `cases`: name -> bool. Fails with the names of the false ones.
  casesCheck = pkgs: name: cases: let
    failed = lib.attrNames (lib.filterAttrs (_: ok: !ok) cases);
  in
    pkgs.runCommand name {} ''
      ${lib.optionalString (failed != []) ''
        echo "FAIL ${lib.concatStringsSep " " failed}" >&2
        exit 1
      ''}
      touch "$out"
    '';

  # Shell lines that print FAIL and set fail=1 when the expectation does not hold.
  expectEq = name: actual: expected:
    lib.optionalString (actual != expected) ''
      echo "FAIL ${name}" >&2
      echo "  expected: ${lib.generators.toPretty {} expected}" >&2
      echo "  actual:   ${lib.generators.toPretty {} actual}" >&2
      fail=1
    '';
  expectTrue = name: cond:
    lib.optionalString (!cond) ''
      echo "FAIL ${name}" >&2
      fail=1
    '';
}
