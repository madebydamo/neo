{...}: {
  flake.modules.nixos.vpn-skills = {
    config,
    lib,
    ...
  }: {
    config.neo.services.vpn.skill.conf = lib.neo.mkServiceSkill {
      service = "vpn";
      inherit config;
      description = "Gluetun shared WireGuard outbound VPN";
      tags = ["neo" "vpn" "gluetun"];
      body = ''
        ## When to Use
        Outbound WireGuard for services that set vpn options; killswitch issues.

        ## Architecture notes
        - gluetun container provides network for opted-in services
        - Options: wireguard private/preshared keys, addresses, provider/countries
        - VPN-routed containers share gluetun's network namespace: listen ports in each service's `vpn.ports` must be unique (asserted at eval time)

        ## Credentials
        - WireGuard keys in `services.vpn` — highly sensitive

        ## Pitfalls
        - Misconfig breaks all VPN-attached services' networking
        - Two services with `vpn.enabled` claiming the same port fail Nix evaluation with a clear conflict list
        - Gluetun reports ready only once its container runs, so routed services no longer fail once at boot with `No such container: vpn`. A later restart of the VPN still leaves them running without it: restart the routed services afterwards

        ## Verification
        - Gluetun healthy; egress IP matches provider
      '';
    };
  };
}
