# neo-<service>.target for every enabled service that declares systemd units.
# Membership rules live in lib.neo.planServiceTargets.
{...}: {
  flake.modules.nixos.service-targets = {
    config,
    lib,
    ...
  }: let
    # A service that never called the unit helpers (config-only services,
    # older plugins) has no
    # systemdUnits option. The module system throws on an undeclared option;
    # `or` does not catch that.
    listOr = svc: name: let
      got = builtins.tryEval (svc.${name} or []);
    in
      if got.success && builtins.isList got.value
      then got.value
      else [];

    services = lib.mapAttrsToList (service: svc: {
      inherit service;
      units = listOr svc "systemdUnits";
      timers = listOr svc "systemdTimers";
    }) (lib.neo.enabledServices config);

    plan = lib.neo.planServiceTargets {inherit services;};

    declared = lib.concatMap (s: s.units) services;
    setupUnits = lib.attrNames (lib.filterAttrs (_: lib.neo.isSetupService) config.systemd.services);
    undeclared = lib.filter (u: !(builtins.elem u declared)) setupUnits;
  in {
    # A setup unit outside every systemdUnits is missing from the web UI and its target.
    assertions = [
      {
        assertion = undeclared == [];
        message = ''
          Setup units built with lib.neo.mkSetupService are not listed in any enabled service's systemdUnits:
            ${lib.concatStringsSep ", " undeclared}
          Add them to mkContainerDefinitions { extraUnits = [ ... ]; } or lib.neo.mkSystemdUnits in the owning option.nix.
        '';
      }
    ];

    systemd.targets = plan.targets;

    systemd.services = lib.mkMerge [
      (lib.mapAttrs (_: partOf: {inherit partOf;}) plan.partOf)
      # The job unit, not a PartOf member: stop reaches it, start and restart do not.
      (lib.mapAttrs (_: stopFrom: {
          unitConfig.StopPropagatedFrom = stopFrom;
        })
        plan.timerStopFrom)
    ];

    # Persistent=false: arming the timer on target start must not catch up a
    # run that elapsed while the target was stopped.
    systemd.timers =
      lib.mapAttrs (_: stopFrom: {
        unitConfig.StopPropagatedFrom = stopFrom;
        timerConfig.Persistent = lib.mkForce false;
      })
      plan.timerStopFrom;
  };
}
