{...}: {
  flake.modules.nixos.homeassistant-skills = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.homeassistant;
    addons = "${cfg.appdata}/addons";
    uid = toString config.neo.core.uid;
    gid = toString config.neo.core.gid;
    port = toString cfg.port;
    neoPort = toString (config.neo.services.neo.port or 8091);
    network = lib.neo.docker.serviceNetwork "homeassistant";
  in {
    config.neo.services.homeassistant.skill.conf = lib.neo.mkServiceSkill {
      service = "homeassistant";
      inherit config cfg;
      description = "Home Assistant smart home hub, configuration file, reverse proxy, devices, add-ons such as Mosquitto, Zigbee2MQTT, Z-Wave JS, Matter Server and ESPHome";
      tags = ["neo" "homeassistant" "smart-home" "automation"];
      title = "Neo · Home Assistant";
      body = ''
        ## When to Use
        Smart home devices, automations, Home Assistant login or onboarding, 400 errors through the proxy, container health, installing an add-on (MQTT broker, Zigbee2MQTT, Z-Wave, Matter, ESPHome).

        ## Architecture notes
        - One container: `homeassistant` (lscr.io/linuxserver/homeassistant, port ${toString cfg.port}), on its own Docker network `app-homeassistant`
        - Image `containers.homeassistant` tracks `:latest` (stable releases). Pin a tag there if an upgrade should wait
        - Appdata is mounted at `/config` (configuration.yaml, `.storage` with accounts and devices, the recorder database)
        - `PUID`/`PGID` come from `neo.core.uid`/`gid`, `TZ` from `neo.core.timeZone`
        - Before every start, `homeassistant-config` (preStart of `docker-homeassistant`) writes a starter `configuration.yaml` when none exists, or appends an `http:` block with `use_x_forwarded_for: true` and `trusted_proxies: [${lib.neo.docker.addressPool}]` when the file has no top-level `http:`. An existing `http:` block is never rewritten; the unit log warns when it lacks those settings
        - Home Assistant 2026.12 moved the HTTP settings into the `.storage/http` store and ignores an `http:` block there (repair issue "HTTP YAML configuration is ignored after migration", fatal from 2027.2.0). The image's version label decides: from 2026.12 the same preStart writes `use_x_forwarded_for` and the trusted proxy pool into `.storage/http` (`stable`, `pending` cleared, YAML migration marked done) and removes only the block Neo added; older images keep getting the YAML block. So the proxy settings survive restarts without the 5 minute "confirm in the UI" step, which cannot be completed from behind the reverse proxy
        - Default: bridge networking on `app-homeassistant`, no mDNS/SSDP discovery. Integrations configured by IP address or cloud work
        - `services.homeassistant.discovery = true` (Find devices automatically): `--network=host`, SWAG proxies to `http://host.docker.internal:${toString cfg.port}` over `neo-host`; the firewall opens UDP 5353 (mDNS) and 1900 (SSDP) and accepts UDP from source port 1900 from private IPv4 ranges (SSDP replies) and TCP to port 1400 from private IPv4 ranges except Docker bridges and the NetBird range (chain `neo-ha-sonos`; Sonos event callbacks, without them the Sonos integration reports "subscriptions failed" and polls; a router between the speakers and the server must allow it too). Port ${toString cfg.port} stays closed to the LAN, Tailscale and NetBird. Cost: the app reaches the host's loopback services like a native service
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

        ## Companion services (add-ons)
        This is the container install of Home Assistant: it has no add-on store. Programs that Home Assistant OS runs as add-ons run here as extra containers, which you set up on request. Use one Docker Compose project, owned by the homeserver user:
        - Project directory `${addons}` (`compose.yaml`, one data folder per program, secrets in `.env` with mode 600). It lies in the app data, so snapshots and backups cover it, and Clear app data deletes it
        - `docker compose -f ${addons}/compose.yaml up -d` after each change; `restart: unless-stopped` brings the containers back after a reboot
        - Neo does not manage these containers: no automatic image updates, not in the web UI status, not on the Access page. Pin a major tag (`:2`, not `:latest`) and update on request with `docker compose pull && docker compose up -d`. Tell the user this once
        - Run as the homeserver user where the image allows it (`user: "${uid}:${gid}"` or `PUID`/`PGID`), and `chown -R ${uid}:${gid}` the data folders
        - Publish no port to the network. A web UI binds to loopback (`127.0.0.1:<port>:<port>`) and the user opens it through an SSH tunnel (`ssh -L <port>:127.0.0.1:<port> <their SSH login>@<server>`). Ports ${neoPort} (Neo web) and ${port} are taken on the host. If the user wants a UI on a subdomain behind the login, that needs a Neo plugin; say so instead of editing SWAG
        - A USB stick belongs to one program. When Zigbee2MQTT or Z-Wave JS UI takes it, remove it from Home Assistant's USB devices (setting `services.homeassistant.devices`) and pass it to the companion with `devices: ["<by-id path>:<by-id path>"]` and `group_add: ["<gid>"]`, the number `stat -c %g <path>` prints on the host

        How Home Assistant reaches a companion depends on Find devices automatically (`services.homeassistant.discovery`, now ${
          if cfg.discovery
          then "on"
          else "off"
        }):
        - Off: put the companion on the external network `${network}` (`networks: { ha: { name: ${network}, external: true } }`). Home Assistant reaches it by container name, e.g. `mosquitto:1883`
        - On: Home Assistant shares the host's network. Publish the companion's port on loopback (`127.0.0.1:1883:1883`); Home Assistant reaches `127.0.0.1:1883`
        - Matter Server needs host networking and IPv6 on the home network, so it works only with Find devices automatically on

        Recipes (add to `services:` in `compose.yaml`, then add the integration in Home Assistant under Settings → Devices & services):
        - **Mosquitto (MQTT broker)**, for Zigbee2MQTT, Tasmota, Shelly, ESPHome over MQTT: image `eclipse-mosquitto:2`, volumes `./mosquitto/config:/mosquitto/config`, `./mosquitto/data:/mosquitto/data`. `mosquitto.conf`: `listener 1883`, `allow_anonymous false`, `password_file /mosquitto/config/passwords`, `persistence true`, `persistence_location /mosquitto/data/`. Create the user with `docker compose run --rm mosquitto mosquitto_passwd -c -b /mosquitto/config/passwords homeassistant <generated password>`; store the password only in `.env`. Integration: MQTT, broker `mosquitto` or `127.0.0.1`, port 1883
        - **Zigbee2MQTT** (instead of ZHA; needs Mosquitto): image `koenkk/zigbee2mqtt:2`, volume `./zigbee2mqtt:/app/data`, the stick under `devices`, environment `TZ`. `configuration.yaml`: `mqtt: { server: "mqtt://mosquitto:1883", user: homeassistant, password: "!secret.yaml mqtt_password" }` (or `mqtt://127.0.0.1:1883` with host networking), `serial: { port: <by-id path>, adapter: <ember|zstack|deconz> }`, `homeassistant: { enabled: true }`, `frontend: { enabled: true, port: 8080 }`. Devices then appear through the MQTT integration. Remove ZHA first; both cannot use the stick
        - **Z-Wave JS UI**: image `zwavejs/zwave-js-ui:11`, volume `./zwave:/usr/src/app/store`, the stick under `devices`, ports `127.0.0.1:8092:8091` (UI on 8092) and, with host networking, `127.0.0.1:3000:3000`. In its UI: Settings → Z-Wave → serial port = the by-id path, generate the security keys; Settings → Home Assistant → WS Server on, port 3000. Integration: Z-Wave, URL `ws://zwave-js-ui:3000` or `ws://127.0.0.1:3000`
        - **Matter Server** (only with Find devices automatically on): image `ghcr.io/home-assistant-libs/python-matter-server:stable`, `network_mode: host`, `security_opt: ["apparmor=unconfined"]`, volume `./matter:/data`. Integration: Matter, URL `ws://127.0.0.1:5580/ws`. Pairing new devices needs the Home Assistant phone app with Bluetooth
        - **ESPHome dashboard** (build and flash ESP boards): image `ghcr.io/esphome/esphome:stable`, volume `./esphome:/config`, port `127.0.0.1:6052:6052`; with Find devices automatically on, `network_mode: host` instead so it sees the boards' status. Home Assistant finds the boards itself with discovery on; otherwise add the ESPHome integration with each board's address
        - **Thread border router (OTBR)**: needs a Thread radio flashed as RCP, host networking, `privileged: true` and kernel IPv6 forwarding. Do not set it up without the user: explain the steps and the risk, and suggest Matter over Wi-Fi or a Thread border router device (Apple TV, Google Nest Hub, SkyConnect on another box) instead

        Check after each change: `docker compose -f ${addons}/compose.yaml ps` (all running), `docker compose logs --tail 50 <name>`, and the integration in Home Assistant shows as loaded.

        ## Pitfalls
        - Zigbee stick not found in Home Assistant: check `ls -l /dev/serial/by-id/` on the host, that the path is in USB devices, and `docker exec homeassistant ls -l <path>`
        - 400 Bad Request through the proxy: `use_x_forwarded_for` or the trusted proxy pool is missing. Up to 2026.11 that is the `http:` block in `configuration.yaml`, from 2026.12 it is `.storage/http` (the container log says "not set-up for reverse proxies" when it is missing, "untrusted proxy" when the address is outside the pool). A `pending` entry in that store is never confirmed from behind the proxy: it reverts after 5 minutes and the 400 comes back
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
