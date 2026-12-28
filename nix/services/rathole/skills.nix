{...}: {
  flake.modules.nixos.rathole-skills = {
    config,
    lib,
    ...
  }: {
    config.neo.services.rathole.skill.conf = lib.neo.mkServiceSkill {
      service = "rathole";
      inherit config;
      description = "Rathole client tunnels to one or more public edges";
      tags = ["neo" "rathole" "tunnel"];
      body = ''
        ## When to Use
        Homeserver without public IP: tunnel 80/443 to one or more streamproxy edges. Two edges keep the apps reachable when one is down.

        ## Architecture notes
        - `services.rathole.servers.<id>` = one edge: `remoteAddr`, `port` (2223), `name`, `token`, `certificateOnly`, `extraServices`, `enabled`
        - One systemd unit per enabled entry, `rathole-<id>`, all running at the same time; `neo-rathole.target` holds them all
        - Older single-server form (`remoteAddr`, `name`, `token` directly in `services.rathole`): unit `rathole`, or `rathole-default` next to enabled `servers` entries. `neo migrate` moves it to `servers.primary`
        - Pairs with streamproxy on each public machine
        - `certificateOnly` (per edge): HTTP tunnel only (Let's Encrypt), no public HTTPS through that edge. To close public HTTPS completely, set it on every edge
        - `isWeb`: when true, every request arriving over the tunnel counts as ingress class `web` regardless of the visitor address the edge streamproxy saw (default false: trust the PROXY header address)
        - Per-service `ingress` (local / tailscale / netbird / web) gates the SWAG vhost; rathole itself stays a shared tunnel

        ## High availability with two edges
        1. On each edge: a streamproxy entry `<name>` with the same domain and `wildcard`, and a token of its own
        2. Here: one `services.rathole.servers.<id>` per edge, with that edge's address and token
        3. DNS: one A record per edge for `<domain>` and `*.<domain>`, plus AAAA only for edges reachable over IPv6
        - All edges end at the same SWAG, so apps, logins and certificates are the same on each
        - Failover is done by the client: it tries the next address when one does not answer. DNS does no health check; remove the record of an edge that stays down for long
        - Let's Encrypt may pick the address of the edge that is down; the renewal then fails and SWAG retries

        ## Credentials
        - `services.rathole.servers.<id>.token` must match the entry on that edge

        ## Pitfalls
        - Token mismatch = silent connection failure, only on that edge
        - `Connection refused` although the edge is up: rathole tries only the first address of `remoteAddr`, often IPv6, and streamproxy takes tunnels on IPv4 only. Use the IPv4 address, or a name without an AAAA record
        - Two clients with the same `name` and token on one edge keep taking the tunnel from each other
        - `certificateOnly` needs Pi-hole with `localIP`, Tailscale split DNS or NetBird `appNames`

        ## Verification
        - `systemctl list-units --all 'rathole*.service'`, then `journalctl -b -u rathole-<id>`
        - Each edge on its own, without DNS: `curl -sk -o /dev/null -w '%{http_code}\n' --resolve <app>.<domain>:443:<edge IP> https://<app>.<domain>/` (not with `certificateOnly`)
        - `dig +short A <app>.<domain>` lists every edge
      '';
    };
  };
}
