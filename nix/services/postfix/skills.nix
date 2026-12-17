{...}: {
  flake.modules.nixos.postfix-skills = {
    config,
    lib,
    ...
  }: {
    config.neo.services.postfix.skill.conf = lib.neo.mkServiceSkill {
      service = "postfix";
      inherit config;
      description = "Postfix SMTP relay that sends the mail of the other servers";
      tags = ["neo" "postfix" "smtp" "mail-relay" "email"];
      body = ''
        ## When to Use
        Emails from apps or other servers do not arrive, a new server must send mail, SPF or Microsoft 365 connector questions.

        ## How it works
        - Senders connect to `mail.<domain>:587`, STARTTLS required, then SMTP AUTH as `<client>@<domain>` with `services.postfix.clients.<client>.password`.
        - Only sender addresses in `services.postfix.senderDomains` pass. Everything goes to `services.postfix.relayHost` (port `relayPort`), or straight to the recipient's MX when it is empty.
        - `services.postfix.ingress` limits port 587 by the sender's address (host firewall chain `neo-postfix`, same classes as SWAG: NetBird range, Tailscale, private ranges = local, rest = web). Postfix runs on the host network so it sees real addresses.
        - TLS uses SWAG's Let's Encrypt certificate, so `mail` must stay in SWAG's certificate and `mail.<domain>` must resolve to this server.

        ## CLI extras
        ```bash
        docker logs postfix 2>&1 | tail -80
        docker exec postfix postqueue -p
        docker exec postfix postqueue -f
        docker exec postfix postconf -n
        ```

        ## Credentials
        - Neo: `services.postfix.clients.<name>.password` (one per sender), `services.postfix.relayPassword` (only with `relayUsername`)

        ## Procedures
        1. New sender: add `services.postfix.clients.<name>` with Generate, then set that app's SMTP to `mail.<domain>`, 587, STARTTLS, login `<name>@<domain>`.
        2. Mail stuck: `postqueue -p` shows the reason (e.g. the upstream refuses the relay's IP), fix it, then `postqueue -f`.

        ## Pitfalls
        - The upstream must trust this server's public IP: SPF of each sender domain, and for Microsoft 365 direct send the inbound connector.
        - Behind a tunnel (rathole) port 587 is not reachable from the Internet; senders then come over NetBird or Tailscale.
        - `Connection refused`/timeout from a sender: check its place is ticked in Reachable from (`iptables -S neo-postfix`).
        - `454 TLS not available` right after setup: SWAG has no certificate with `mail` yet; wait for SWAG to renew it.

        ## Verification
        - `docker exec postfix /scripts/healthcheck.sh` prints All OK
        - From another host: `openssl s_client -starttls smtp -connect mail.<domain>:587` shows a valid certificate
      '';
    };
  };
}
