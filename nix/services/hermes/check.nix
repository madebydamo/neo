# The web UI runs neo-hermes-auth through sudo as hermes: sudoers must match the
# unversioned writeShellApplication path, and the env must not go through env(1).
{...}: {
  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    sudoLib = builtins.readFile ../../lib/sudo.nix;
    helperExec = builtins.readFile ../../../cli/src/commands/web/helper_exec.rs;
  in {
    checks.hermes-auth-sudo = (import ../../output/_check.nix {inherit lib;}).problemsCheck pkgs "hermes-auth-sudo" "ok" (
      lib.optional (!lib.hasInfix "/nix/store/*-\${pname}/bin/" sudoLib)
      "mkSudoCommand must allow unversioned /nix/store/*-pname/bin/name (writeShellApplication)"
      ++ lib.optional (lib.hasInfix "\"env\".to_string()" helperExec || lib.hasInfix "\"env\".into()" helperExec)
      "helper_exec must not wrap OAuth sudo in env(1); use SETENV VAR=value so sudoers matches neo-hermes-auth"
    );
  };
}
