# Firewall helpers for host services that bind loopback but must stay reachable
# from Docker: DNAT from the neo-host bridge rewrites host.docker.internal
# traffic to loopback (route_localnet: nix/modules/core/docker-to-localhost.nix).
{lib, ...}: let
  inherit ((import ./docker.nix {inherit lib;}).libExtensions.docker.neo.docker) hostNetwork;
in {
  libExtensions.firewall = {
    neo = {
      # Host TCP ports on 127.0.0.1 that containers on neo-host reach as host.docker.internal.
      mkDockerToLocalhostForward = ports:
        with lib; let
          portList = toList ports;
          rule = iface: port: "PREROUTING -i ${iface} -p tcp --dport ${toString port} -j DNAT --to-destination 127.0.0.1:${toString port}";
          dnatLine = iface: port: ''
            iptables -t nat -C ${rule iface port} 2>/dev/null || \
              iptables -t nat -A ${rule iface port}
          '';
          undnatLine = iface: port: ''
            iptables -t nat -D ${rule iface port} 2>/dev/null || true
          '';
          # Only the neo-host bridge: SWAG and the containers with mkHostAccess.
          ifaces = [hostNetwork];
          # Rules of older configs that forwarded from every bridge.
          # Remove after 2027-01: every server has switched once since 2026-11-14 (neo-host only).
          legacyIfaces = ["br+" "docker0"];
        in
          mkIf (portList != []) {
            networking.firewall.extraCommands =
              concatMapStrings (
                port:
                  concatMapStrings (iface: undnatLine iface port) legacyIfaces
                  + concatMapStrings (iface: dnatLine iface port) ifaces
              )
              portList;
            networking.firewall.extraStopCommands =
              concatMapStrings (
                port: concatMapStrings (iface: undnatLine iface port) ifaces
              )
              portList;
          };
    };
  };
}
