# The web UI runs neo-hermes-auth through sudo as hermes: sudoers must match the
# unversioned writeShellApplication path, and the env must not go through env(1).
{...}: {
  perSystem = {pkgs, ...}: {
    checks.hermes-auth-sudo = pkgs.runCommand "hermes-auth-sudo" {} ''
      set -euo pipefail
      sudoLib=${../../lib/sudo.nix}
      helperExec=${../../../cli/src/commands/web/helper_exec.rs}

      if ! grep -q '/nix/store/\*-''${pname}/bin/' "$sudoLib"; then
        echo "FAIL mkSudoCommand must allow unversioned /nix/store/*-pname/bin/name (writeShellApplication)" >&2
        exit 1
      fi
      if grep -qE '"env"(\.to_string\(\)|\.into\(\))' "$helperExec"; then
        echo "FAIL helper_exec must not wrap OAuth sudo in env(1); use SETENV VAR=value so sudoers matches neo-hermes-auth" >&2
        exit 1
      fi

      touch "$out"
    '';
  };
}
