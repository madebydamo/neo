# Each binary gets its eval-time path, /run/current-system/sw/bin and /nix/store globs; the globs
# rely on `Defaults fast_glob` (core/base.nix), else sudo reads all of /nix/store on every call.
{lib, ...}: {
  libExtensions.sudo = {
    neo = rec {
      # SETENV lets the caller pass VAR=value on the sudo command line
      # (HERMES_HOME, PATH, …). Do not wrap the allowed binary in env(1):
      # sudo then matches env, which is not in the rule and asks for a password.
      defaultSudoCommandOptions = ["NOPASSWD" "SETENV"];

      mkSudoCommand = {
        package,
        name,
        options ? defaultSudoCommandOptions,
        pname ? package.pname or (lib.getName package),
      }: [
        {
          command = "${package}/bin/${name}";
          inherit options;
        }
        {
          command = "/run/current-system/sw/bin/${name}";
          inherit options;
        }
        {
          command = "/nix/store/*-${pname}-*/bin/${name}";
          inherit options;
        }
        {
          command = "/nix/store/*-${pname}/bin/${name}";
          inherit options;
        }
      ];

      mkSudoExtraRules = {
        users ? [],
        groups ? [],
        # String, matching NixOS types.str (default ALL:ALL when omitted).
        runAs ? null,
        commands ? [],
        all ? false,
        options ? defaultSudoCommandOptions,
      }:
        assert lib.assertMsg (runAs == null || builtins.isString runAs)
        ''lib.neo.mkSudoExtraRules: runAs must be a string (NixOS security.sudo.extraRules.*.runAs), e.g. "hermes" not ["hermes"]''; let
          expand = cmd:
            if cmd ? package && cmd ? name
            then
              mkSudoCommand (cmd
                // {
                  options = cmd.options or options;
                })
            else if cmd ? command
            then [
              {
                command = cmd.command;
                options = cmd.options or options;
              }
            ]
            else throw "lib.neo.mkSudoExtraRules: each command needs { package, name } or { command }";

          commandList =
            if all
            then [
              {
                command = "ALL";
                inherit options;
              }
            ]
            else lib.concatMap expand commands;
        in [
          (
            {commands = commandList;}
            // lib.optionalAttrs (users != []) {inherit users;}
            // lib.optionalAttrs (groups != []) {inherit groups;}
            // lib.optionalAttrs (runAs != null && runAs != "") {inherit runAs;}
          )
        ];
    };
  };
}
