# The web UI runs neo-hermes-auth through sudo as hermes: sudoers must match the
# unversioned writeShellApplication path, and the env must not go through env(1).
# Also check that hermes gets deterministic uid/gid derived from core.uid/gid so
# restores keep matching file ownership.
{
  config,
  inputs,
  lib,
  ...
}: let
  e = import ../../output/_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  eval = e.evalNeo {
    modules = [
      {
        neo.core.uid = 1200;
        neo.core.gid = 1300;
        neo.services.hermes = {
          enabled = true;
          dashboardPassword = "test-password";
        };
      }
    ];
  };
  uid = eval.config.users.users.hermes.uid or null;
  gid = eval.config.users.groups.hermes.gid or null;
  idProblems =
    lib.optional (uid != 1202) "users.users.hermes.uid must be core.uid + 2 (expected 1202, got ${toString uid})"
    ++ lib.optional (gid != 1302) "users.groups.hermes.gid must be core.gid + 2 (expected 1302, got ${toString gid})";
in {
  perSystem = {pkgs, ...}: let
    sudoLib = builtins.readFile ../../lib/sudo.nix;
    helperExec = builtins.readFile ../../../cli/src/commands/web/helper_exec.rs;
    check = import ../../output/_check.nix {inherit lib;};
  in {
    checks.hermes-auth-sudo = check.problemsCheck pkgs "hermes-auth-sudo" "ok" (
      lib.optional (!lib.hasInfix "/nix/store/*-\${pname}/bin/" sudoLib)
      "mkSudoCommand must allow unversioned /nix/store/*-pname/bin/name (writeShellApplication)"
      ++ lib.optional (lib.hasInfix "\"env\".to_string()" helperExec || lib.hasInfix "\"env\".into()" helperExec)
      "helper_exec must not wrap OAuth sudo in env(1); use SETENV VAR=value so sudoers matches neo-hermes-auth"
    );
    checks.hermes-fixed-ids = check.problemsCheck pkgs "hermes-fixed-ids" "ok" idProblems;
  };
}
