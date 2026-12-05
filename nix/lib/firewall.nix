# Firewall helpers for host services that bind loopback but must stay reachable
# from Docker: DNAT from the neo-host bridge rewrites host.docker.internal
# traffic to loopback (route_localnet: nix/modules/core/docker-to-localhost.nix).
{lib, ...}: let
  inherit ((import ./docker.nix {inherit lib;}).libExtensions.docker.neo.docker) hostNetwork;
in {
  libExtensions.firewall = {
    neo = {
      # Ports: list of host TCP ports listening on 127.0.0.1 that SWAG (or
      # another container with lib.neo.docker.mkHostAccess) must reach via
      # host.docker.internal.
      # Only emits mergeable firewall rules (not route_localnet).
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
          # Only the neo-host bridge (lib.neo.docker.hostNetwork): SWAG and
          # the few containers with mkHostAccess, not every app.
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
