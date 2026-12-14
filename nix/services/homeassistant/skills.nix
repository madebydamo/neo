{...}: {
  flake.modules.nixos.homeassistant-skills = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.homeassistant;
  in {
    config.neo.services.homeassistant.skill.conf = lib.neo.mkServiceSkill {
      service = "homeassistant";
      inherit config cfg;
      description = "Home Assistant smart home hub, configuration file, reverse proxy, devices";
      tags = ["neo" "homeassistant" "smart-home" "automation"];
      title = "Neo · Home Assistant";
      body = ''
        ## When to Use
        Smart home devices, automations, Home Assistant login or onboarding, 400 errors through the proxy, container health.

        ## Architecture notes
        - One container: `homeassistant` (lscr.io/linuxserver/homeassistant, port ${toString cfg.port}), on its own Docker network `app-homeassistant`
        - Image `containers.homeassistant` tracks `:latest` (stable releases). Pin a tag there if an upgrade should wait
        - Appdata is mounted at `/config` (configuration.yaml, `.storage` with accounts and devices, the recorder database)
        - `PUID`/`PGID` come from `neo.core.uid`/`gid`, `TZ` from `neo.core.timeZone`
        - Before every start, `homeassistant-config` (preStart of `docker-homeassistant`) writes a starter `configuration.yaml` when none exists, or appends an `http:` block with `use_x_forwarded_for: true` and `trusted_proxies: [${lib.neo.docker.addressPool}]` when the file has no top-level `http:`. An existing `http:` block is never rewritten; the unit log warns when it lacks those settings
        - Default: bridge networking on `app-homeassistant`, no mDNS/SSDP discovery. Integrations configured by IP address or cloud work
        - `services.homeassistant.discovery = true` (Find devices automatically): `--network=host`, SWAG proxies to `http://host.docker.internal:${toString cfg.port}` over `neo-host`; the firewall opens UDP 5353 (mDNS) and 1900 (SSDP) and accepts UDP from source port 1900 from private ranges (SSDP replies). Port ${toString cfg.port} stays closed to the LAN, Tailscale and NetBird. Cost: the app reaches the host's loopback services like a native service
        - `services.homeassistant.bluetooth = true`: BlueZ on the host (`hardware.bluetooth`), `/run/dbus` mounted read-only, `NET_ADMIN` and `NET_RAW` (the image then sets those capabilities on its python). Home Assistant talks to BlueZ over D-Bus. Kernel Bluetooth sockets exist only in the host network namespace, so adapter recovery and other raw-socket features need `discovery` as well
        - `services.homeassistant.devices` (USB devices) passes each path as `--device=<path>:<path>`; prefer `/dev/serial/by-id/…` names. In Home Assistant pick the same path (ZHA for Zigbee). Z-Wave needs a Z-Wave JS server and Thread an OpenThread Border Router; Neo ships neither. `ATTACHED_DEVICES_PERMS` lists them, so the image's init adds its app user `abc` to each device's group
        - A listed device that is missing stops the container from starting: preStart `homeassistant-devices` logs `device … is not plugged in`. After replugging a stick, restart `docker-homeassistant` (Docker copies the device node at start)
        - Metrics: while a monitoring agent runs here, preStart adds `prometheus: { requires_auth: false }` to configuration.yaml (only when there is no top-level `prometheus:`; it warns when the user's block lacks `requires_auth: false`). The agent scrapes `/api/prometheus` (scrape `hass`, on `app-homeassistant`, or `127.0.0.1:${toString cfg.port}` with discovery); SWAG answers 404 there. Grafana dashboard "Home Assistant", alert `battery-low` (below 15 % for 1 h). Metric names: `homeassistant_<domain>_<quantity>_<unit>` with labels `entity`, `friendly_name`, `domain`
        - `GET /manifest.json` needs no login and is the Docker healthcheck. No path skips tinyauth

        ## Credentials
        - Edge: tinyauth (follows Default login)
        - App accounts live in Home Assistant (`/config/.storage`). Neo stores no Home Assistant password or token
        - The phone app cannot pass tinyauth. It works only with `services.homeassistant.auth.enabled = false`, then Home Assistant's own login (with its IP ban and optional two-factor) is the only gate

        ## Procedures
        1. systemctl status docker-homeassistant; journalctl -b -u docker-homeassistant | grep homeassistant:
        2. docker exec swag curl -fsS -o /dev/null -w '%{http_code}\n' http://homeassistant:${toString cfg.port}/manifest.json
        3. Open the public URL, pass tinyauth, and on a fresh appdata create the owner account in onboarding
        4. After editing configuration.yaml, check it in Developer tools → YAML → Check configuration, then restart from the UI or `systemctl restart docker-homeassistant`

        ## Pitfalls
        - Zigbee stick not found in Home Assistant: check `ls -l /dev/serial/by-id/` on the host, that the path is in USB devices, and `docker exec homeassistant ls -l <path>`
        - 400 Bad Request through the proxy: the `http:` block is missing `use_x_forwarded_for` or the trusted proxy range. The container log says "untrusted proxy"
        - Do not add proxy headers in SWAG: proxy.conf already sets Host and the WebSocket headers; a duplicate Host gives 400
        - Turning off Require login puts Home Assistant's login page on every ingress it allows. Prefer limiting ingress to tailscale/netbird for that
        - Clearing appdata deletes accounts, devices, automations and history

        ## Verification
        - The healthcheck is healthy and the public UI returns 302 to tinyauth when Require login is on
        - After login the dashboard loads and stays connected (WebSocket), with no "untrusted proxy" lines in the container log
      '';
    };
  };
}
