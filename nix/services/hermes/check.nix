# The web UI runs neo-hermes-auth through sudo as hermes: sudoers must match the
# unversioned writeShellApplication path, and the env must not go through env(1).
# Also check that hermes has no declared uid/gid: NixOS never renumbers an existing
# account, and hermes-reown fixes the file ownership after a restore.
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
    lib.optional (uid != null) "users.users.hermes.uid must stay unset (got ${toString uid})"
    ++ lib.optional (gid != null) "users.groups.hermes.gid must stay unset (got ${toString gid})";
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
    checks.hermes-unpinned-ids = check.problemsCheck pkgs "hermes-unpinned-ids" "ok" idProblems;
  };
}
