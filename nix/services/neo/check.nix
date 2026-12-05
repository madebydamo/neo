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
  eval = e.evalNeo {modules = [{neo.services.neo.enabled = true;}];};
  configPath = eval.config.neo.neo-cli.server.configPath;

  bootstrap = eval.config.systemd.services.neo-bootstrap;
  web = eval.config.systemd.services.neo-web;
  pre = bootstrap.serviceConfig.ExecStartPre or [];
  preList =
    if builtins.isList pre
    then pre
    else [pre];
  privileged = builtins.any (p: lib.hasPrefix "+" (toString p)) preList;
  activation = eval.config.system.activationScripts.neo-bootstrap-config;
  activationText = activation.text or activation;
  ownsRepo =
    lib.hasInfix "chown homeserver:homeserver" activationText
    && lib.hasInfix configPath activationText
    && lib.hasInfix "mkdir -p" activationText;
  webRequires = builtins.elem "neo-bootstrap.service" (web.requires or []);
  webAfter = builtins.elem "neo-bootstrap.service" (web.after or []);
  wanted = builtins.elem "multi-user.target" (bootstrap.wantedBy or []);
  runsAsHomeserver = (bootstrap.serviceConfig.User or "") == "homeserver";
  noRestartOnSwitch =
    (bootstrap.stopIfChanged or true)
    == false
    && (bootstrap.restartIfChanged or true) == false;
  inUpdater = lib.hasInfix "systemd.services.neo-bootstrap" (builtins.readFile ../system-updater/default.nix);

  problems =
    lib.optional (!privileged) "neo-bootstrap ExecStartPre must run as root ('+' prefix) so it can mkdir under root-owned AppData\n${builtins.toJSON preList}"
    ++ lib.optional (!ownsRepo) "neo-bootstrap activation must mkdir and chown the server config repo to homeserver\n${activationText}"
    ++ lib.optional (!webRequires || !webAfter) "neo-web must require and order after neo-bootstrap.service"
    ++ lib.optional (!wanted) "neo-bootstrap must be wanted by multi-user.target"
    ++ lib.optional (!runsAsHomeserver) "neo-bootstrap main process must run as homeserver"
    ++ lib.optional (!noRestartOnSwitch) "neo-bootstrap must set stopIfChanged=restartIfChanged=false so activate does not restart it under the system lock"
    ++ lib.optional inUpdater "neo-bootstrap must be defined on the neo web service, not system-updater";
in {
  perSystem = {pkgs, ...}: {
    checks.neo-bootstrap = (import ../../output/_check.nix {inherit lib;}).problemsCheck pkgs "neo-bootstrap" "ok" problems;
  };
}
