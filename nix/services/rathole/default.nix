{...}: {
  flake.modules.nixos.rathole = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.rathole;
      tunnels = import ./_tunnels.nix {inherit lib;} cfg;
      # Deliver HTTPS to SWAG's PROXY-protocol listener so streamproxy can pass real client IPs.
      swagHttpsPP = config.neo.services.swag.localHttpsProxyProtocolPort;

      stanza = tunnel: suffix: localAddr: ''
        [client.services.${tunnel.name}_${suffix}]
        token = "${tunnel.token}"
        local_addr = "${localAddr}"
      '';
      configText = tunnel:
        concatStringsSep "\n" (
          [
            ''
              [client]
              remote_addr = "${tunnel.remoteAddr}:${toString tunnel.port}"
            ''
            (stanza tunnel "http" "127.0.0.1:80")
          ]
          ++ optional (!tunnel.certificateOnly) (stanza tunnel "https" "127.0.0.1:${toString swagHttpsPP}")
          ++ mapAttrsToList (name: svc: stanza tunnel name svc.localAddr) tunnel.extraServices
        );

      templateName = unit:
        if unit == "rathole"
        then "rathole-client.toml"
        else "${unit}.toml";

      place = t: "${t.remoteAddr}:${toString t.port} ${t.name}";
      places = map place (attrValues tunnels);
      duplicates = filter (t: count (p: p == place t) places > 1) (attrValues tunnels);
      badIds = filter (id: builtins.match "[A-Za-z0-9][A-Za-z0-9_-]*" id == null) (attrNames cfg.servers);
      singleUnused = !elem cfg.remoteAddr [null ""] && (cfg.servers.default.enabled or false);
    in {
      config = mkIf cfg.enabled {
        assertions =
          [
            {
              assertion = tunnels != {};
              message = "neo.services.rathole: add a tunnel server (services.rathole.servers.<name>) and leave at least one switched on.";
            }
            {
              assertion = badIds == [];
              message = "neo.services.rathole.servers: ${concatMapStringsSep ", " builtins.toJSON badIds} may only use letters, digits, - and _, and must start with a letter or digit.";
            }
            {
              assertion = duplicates == [];
              message = "neo.services.rathole: ${concatMapStringsSep " and " (t: t.setting) duplicates} use the same homeserver name on the same tunnel server; keep one of them.";
            }
            {
              assertion = !any (t: t.certificateOnly) (attrValues tunnels) || lib.neo.privateHostnameDnsActive config;
              message = "neo.services.rathole: certificateOnly (${concatMapStringsSep ", " (t: t.setting) (filter (t: t.certificateOnly) (attrValues tunnels))}) requires Pi-hole with localIP, Tailscale split DNS or NetBird app names (services.netbird.appNames), so services remain reachable on LAN, the tailnet or the NetBird network after public HTTPS is dropped.";
            }
            {
              assertion = !(cfg.isWeb && (config.neo.services.streamproxy.enabled or false));
              message = "neo.services.rathole.isWeb cannot be enabled together with services.streamproxy on the same machine: both share SWAG's PROXY-protocol port.";
            }
          ]
          ++ concatMap (t:
            map (key: {
              assertion = t.${key} != "";
              message = "${t.setting}: set ${key}.";
            }) ["remoteAddr" "name" "token"])
          (attrValues tunnels);

        warnings = optional singleUnused "neo.services.rathole: the tunnel server set directly in services.rathole is not used, because services.rathole.servers.default takes its place. Give it a name of its own in services.rathole.servers.";

        neo.core.secrets.templates = mapAttrs' (unit: tunnel:
          nameValuePair (templateName unit) {
            content = configText tunnel;
            restartUnits = ["${unit}.service"];
          })
        tunnels;

        systemd.services =
          mapAttrs (unit: tunnel: {
            description = "Rathole client tunnel to ${tunnel.remoteAddr}";
            after = ["network-online.target"];
            wants = ["network-online.target"];
            wantedBy = ["multi-user.target"];
            serviceConfig = {
              LoadCredential = "config.toml:${config.neo.core.secrets.templates.${templateName unit}.path}";
              ExecStart = "${pkgs.rathole}/bin/rathole --client %d/config.toml";
              Restart = "always";
              RestartSec = 5;
              DynamicUser = true;
            };
          })
          tunnels;
      };
    };
}
