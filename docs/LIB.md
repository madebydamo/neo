# `lib.neo` reference

Everything a plugin (or a core service) can read from `config.neo` and call from `lib.neo`. How to put a plugin together: [Plugin development](PLUGIN-DEVELOPMENT.md).

## `config.neo` values

| Value | Type, default | Use |
|-------|---------------|-----|
| `config.neo.core.volumes.root` | str, `/var/neo` | Root of all Neo volumes |
| `config.neo.core.volumes.appdata` | str, `<root>/DATA/AppData` | Per-service state: `<appdata>/<name>` |
| `config.neo.core.volumes.data` | str, `<root>/DATA` | Shared data root |
| `config.neo.core.volumes.media` | str, `<root>/DATA/Media` | Media library |
| `config.neo.core.volumes.documents` | str, `<root>/DATA/Documents` | Documents |
| `config.neo.core.uid` / `gid` | int, `1000` | uid/gid of the `homeserver` user; `PUID`/`PGID`, file ownership |
| `config.neo.core.timeZone` | str, `Europe/Zurich` | `TZ` |
| `config.neo.core.timeServers` | listOf str, `[ "pool.ntp.org" ]` | `networking.timeServers` (systemd-timesyncd) |
| `config.neo.core.hostname` | str, `nixos` | Hostname |
| `config.neo.core.git.users` | list of str, internal | Append a local user that needs the machine git key and tokens |
| `config.neo.core.containerImages.<container>` | nix2container image, internal | The image a container runs, built by the plugin; set it inside `mkIf cfg.enabled`. Neo sets the container's `image` (`"<name>:<tag>"`, name from `buildImage`) and `pull = "never"`, loads it at each container start, copies it before a switch stops anything and removes old tags after it. List the container with `null` in `mkContainerDefinitions` ([Plugin development](PLUGIN-DEVELOPMENT.md#image-built-by-the-plugin)). Module argument `nix2container` is Neo's pin |
| `config.neo.services.swag.domain` | null or str, `null` | Primary domain; public URL is `https://<subdomain>.<domain>` |
| `config.neo.services.tinyauth.enabled` | bool | Whether edge auth runs (`authBlock` already checks it) |
| `config.neo.monitoring.apps.<service>` | attrs, `{}` | Metrics endpoints and Grafana dashboards of an app; see [Metrics and dashboards](#metrics-and-dashboards-libneografana) |
| `config.neo.monitoring.collecting` | bool, read-only | True while the monitoring agent runs on this machine: turn the app's metrics exporter on with it |
| `config.neo.services.<name>.*` | | Your own options, plus `subdomain`, `auth`, `containers`, `appdata`, `systemdUnits` from the helpers. Other services' options can be read the same way (guard with `or`, the service may be off) |

The `homeserver` user and group own all appdata. It is in the `docker` group.

## `lib.neo` functions

`inputs.neo.lib` is nixpkgs' `lib` extended with `lib.neo`. Every file in `nix/lib/` contributes one `libExtensions.<name>.neo` attrset; `nix/lib/default.nix` deep-merges them. The list below is complete. Items marked **internal** are used by Neo's own modules; plugins rarely need them.

### Option wrappers

| Function | Arguments | Returns |
|----------|-----------|---------|
| `mkOption` | Same as `lib.mkOption`, plus optional `rank` (int), `helper` (from `mkHelper`), `ui` (from `ui.mkUi`) | Option with the extra keys attached |
| `mkSecretOption` | Same as `mkOption` (`type` defaults to `types.str`) | Option tagged `secret = true`: masked in the web UI, moved to `secrets.yaml` / `secrets.sops.yaml` by the operator. See [Secrets](#secrets) |
| `mkEnableOption` | `description: args:`, both required; `args` is an attrset like `{rank = 0; ui = …;}` (may be `{}`) | `lib.mkEnableOption description // args` |

```nix
enabled = lib.neo.mkEnableOption "MyApp" {rank = 0;};
token = lib.neo.mkOption {
  type = lib.types.str;
  default = "";
  description = "API token";
  rank = 10;
  helper = lib.neo.helpers.randomToken;
};
```

### Option sets for a service submodule

Merge these with `//` into `neo.services.<name>`'s `options`.

| Function | Arguments (defaults) | Adds |
|----------|---------------------|------|
| `mkReverseProxyOptions` | `{ subdomain ? null, auth ? null, customDomains ? [], ingress ? null, proxyTo ? null }`. `auth` is `{ enabled ? true, publicPaths ? [], available ? true }`. `proxyTo` is `{ app, port ? <the service's port>, maxBodySize ? "0", auth ? true, proxyPass ? null, … }` (any `mkSubdomainProxyConf` argument; `app` is its `upstream`): SWAG then writes that vhost and the service needs no `swag.nix` | `subdomain` (rank 100), `ingress` (105), `geo.{countryWhitelist,countryBlacklist,continentBlacklist,ipWhitelist,ipBlacklist}` (107), `auth.{enabled,publicPaths}` (120), `customDomains` (130), internal `proxyConf` and `proxyTo`. All in the Access group, except `geo` in the Geo & IP filter group (`ui.groups.geo`). `ingress` and `auth.enabled` follow Default access (`neo.access.defaultIngress` / `defaultLogin`) unless passed here, which fixes them for the app. Each `geo` field follows the same field of `neo.access.defaultGeo` until the app sets it. `available = false` hides `auth` and defaults it off |
| `mkSsoOption` | `{ description ? …, rank ? 125, label ? "Sign in with the login page" }` | Bool `sso` that follows `neo.access.defaultSso`. Declare it as `sso`; inside `mkIf cfg.sso` register `neo.services.tinyauth.oidcClients.<id>` (example `nix/services/vaultwarden`) |
| `mkInheritedOption` | `mkOption` args plus `from` (settings path, `"core.hostname"`), `fromLabel ? null`, `fromModule ? false` | An option whose default is another setting or computed from it. `default` is the real value (no null checks in consumers); the web UI shows "from <label>" and "Use <label>". `fromModule = true`: a module assigns the value with `mkDefault` (nix/modules/core/access.nix). Check `inherited-defaults` |
| `serviceSubOptions` | `options name` | The options inside `neo.services.<name>`, `{}` when it is no submodule; **internal** (Access page, Default access) |
| `mkVpnOptions` | `{ containers ? [], internalContainers ? [], ports ? [], networks ? [], enabled ? false }` | `vpn.enabled` (110, Access group) plus internal `vpn.containers`, `internalContainers`, `ports`, `networks`. When enabled, `containers` join gluetun's network; `ports` must be unique across VPN-routed services. `networks` is also applied to `containers` and `internalContainers` |
| `mkContainerDefinitions` | Attrset `{ <container> = "<image>" or null; … }` plus optional `extraUnits ? []`, `timerUnits ? []`, `rank ? 300` | `containers.<container>` image options (Advanced group), internal `systemdUnits` (`docker-<container>` + extras + timers), internal `systemdTimers`. `null`: a container whose image is built with Nix (`neo.core.containerImages`) gets its unit but no image option |
| `mkSystemdUnits` | List of unit names without `.service` | Internal `systemdUnits`. For services without containers |
| `mkSystemdTimers` | List of unit names | Internal `systemdTimers`: the target arms `<unit>.timer` instead of starting the job. Units must also be in `systemdUnits` |
| `mkAppdata` | Absolute path, usually `"${config.neo.core.volumes.appdata}/<name>"` | Internal `appdata` used by Clear appdata, snapshots and skills |
| `mkServiceMeta` | `{ icon ? null, tagline ? "", description ? "", notes ? "", replaces ? [], privacy ? [], license ? null, deprecated ? null, projectUrl ? null, githubUrl ? null, releaseUrl ? null, screenshots ? [], rank ? null, iframeCompatible ? true, category ? "Other", ownLogin ? null }`. `ownLogin` names the app's own accounts ("Immich accounts") for the Access page; null when it has none (may be computed from the app's settings in `option.nix`, never set in `default.nix` under `mkIf cfg.enabled`: that recurses). `icon` is a URL string or a path (`./icon.svg`, png, webp, ico); paths are served at `/service-icons/…`. `screenshots` is a list of `{ url, caption ? null }`. `tagline` is one line for the grid card (empty: first line of `description`), `notes` the collapsed "Good to know" for operators, `replaces` familiar products (`["Google Photos"]`), `privacy` privacy map category ids. `license` is `{ spdx, url, openSource ? true, note ? "" }` (linked in the pane; `openSource = false` shows "Not fully open source" with the note). `deprecated` is `{ reason, instead, alternatives ? [] }`: the service is hidden from the grid and privacy map unless enabled, and the pane shows the notice with links to the alternatives | Internal `meta`, shown on the Services grid, navigator and option pane. `rank` sorts the grid; set `iframeCompatible = false` for apps that refuse to load in the navigator iframe |
| `mkSkillOptions` | `{ enabled ? true }` | `skill.enabled` (200, AI assistant group) and internal `skill.conf`, set by `skills.nix` |
| `mkAdditionalMountPoints` | `{ rank ? 20, app ? "the app", example ? "/data/Holiday photos", description ? … }` (`app` and `example` fill the texts) | `additionalMountPoints`: list of `{ localPath, containerPath }` for extra bind mounts |
| `mkSshConnectionOptions` | `{ rankBase ? 10, defaultSshKey ? "/home/homeserver/.ssh/id_ed25519", hostDescription, userDescription, sshKeyDescription, extraOptionsDescription }` (descriptions have defaults) | `host`, `user`, `sshKey`, `extraOptions` at ranks `rankBase` … `rankBase + 30` |

```nix
// lib.neo.mkAdditionalMountPoints {rank = 30;}
# default.nix:
volumes = ["${appdata}:/config"] ++ lib.neo.toOciBindMounts cfg.additionalMountPoints;
```

### Secrets

The operator decides where secret settings live (Settings → Secrets or `neo secrets split|enable`): inline in `settings.toml`, in a plain `secrets.yaml`, or encrypted in `secrets.sops.yaml`. A plugin works the same in all three if it follows these rules. Options declared with plain `mkOption` keep working, but their values always stay in `settings.toml` in plain text.

On an encrypted config, a secret option evaluates to a placeholder (`@NEO_SECRET:services/myapp/adminPassword@`). The real value is filled in only when the system activates, by root, into files under `/run/neo-secrets/rendered/`. The service code therefore passes the option on as a string and never inspects it:

- **Container environment:** `neo.core.secrets.containerEnv.<container> = { VAR = cfg.secret; };` renders an env file, adds it to the container's `environmentFiles`, and restarts `docker-<container>` when it changes. A null value is left out, so an unset secret reaches the service's own assertion instead of a type error.
- **Files:** `neo.core.secrets.templates."<name>" = { content = "…${cfg.secret}…"; owner; group; mode ? "0400"; restartUnits ? []; copies ? []; };` (or `env = { … }` for an env file). Read it from `config.neo.core.secrets.templates."<name>".path`; `copies` writes the same file to paths the app expects (for example in appdata). DynamicUser units take it with `LoadCredential`.
- **Derived values:** never hash or encode a secret in Nix. Use `lib.neo.secrets.sha256 s`, `lib.neo.secrets.base64 s` (computed when the system activates) and `lib.neo.secrets.jsonString s` (a quoted JSON string, for JSON or JS files).
- **SWAG lines with a secret** (an `Authorization` header, for example): `let snip = lib.neo.secrets.swagSnippet config "myapp-auth" "proxy_set_header Authorization \"Bearer ${cfg.token}\";"; in` put `${snip.include}` in the proxy conf and set `neo.core.secrets.templates = snip.templates;`.
- **Required secrets:** `assertions = lib.neo.requireSecrets "myapp" cfg [ "dbPassword" { name = "secretKey"; minLength = 50; hint ? …; } ];`. Optional per entry: `forbid = [ "change-me" ]` (example values that do not count as set), `pattern = "[A-Za-z0-9]{32}"` with `requirement = "be exactly 32 alphanumeric characters"` (regex a plain value must match, and the text after "must" in the message). A placeholder counts as set, and the length and pattern are only checked on a plain value (`lib.neo.secrets.isLongEnough n v`, for your own rules). `lib.neo.isSet v` is the plain "neither null nor empty" test.

The build fails if a placeholder would end up in a container or unit `environment` or in `/etc` text. Rendered files live under `lib.neo.secretsDir` (`/run/neo-secrets`); use the `.path` of a template rather than building paths yourself.

### Containers and units

| Function | Arguments | Returns |
|----------|-----------|---------|
| `toOciBindMounts` | List of `{ localPath, containerPath }` | List of `"host:container"` strings |
| `mkPostgresSidecar` | `config`, `{ name, image, appdata, db, user ? db, password ? null, dataPath ? "/var/lib/postgresql/data", dataDir ? "pgdata", environment ? {}, health ? null, extraOptions ? [], network ? null, majorUpgrade ? false }` | Module fragment for `mkMerge`: the Postgres container on its service network (list `name` in `mkContainerDefinitions`) or on `network`, its data directory (`containerDirs`), `POSTGRES_PASSWORD` through the secrets. `majorUpgrade`: when the image is a newer major than the cluster on disk, the unit start runs the image's `-upgrade` variant once (Immich's images ship one: `pg_upgrade`, old cluster kept as `<dataDir>/<old major>.bak`), then the plain image; an image without that variant fails the start with a message |
| `mkRedisSidecar` | `config`, `{ name, image, appdata ? null, dataDir ? "redisdata", cmd ? [], health ? null, network ? null }` | Module fragment for `mkMerge`: the Redis container on its service network or `network`; without `appdata` it keeps nothing on disk |
| `dockerHealthOptions` | `{ cmd, interval, timeout, retries, startPeriod ? null }` | `--health-*` flags for `extraOptions` |
| `linuxserverEnv` | `config` | `{ PUID; PGID; TZ; }` from `neo.core.uid`, `gid` and `timeZone`; merge into a container's `environment` with `//` |
| `mkSetupService` | `{ pkgs, name, description, script, containers ? [], attachTo ? containers, after ? [], wants ? [], requires ? [], bindsTo ? [], partOf ? [], before ? [], wantedBy ? [], path ? [], environment ? {}, retryInterval ? 60, maxAttempts ? null, blocking ? false, serviceConfig ? {}, unitConfig ? {} }` | A `systemd.services.<name>` value. `After`/`Requires` on `docker-<c>` for each of `containers`; `docker-<c>` of `attachTo` wants it. `script` is one attempt under `bash -e`, retried every `retryInterval` s until exit 0 (`null` = one attempt, then `Restart=on-failure`); `maxAttempts` gives up. `RemainAfterExit` always; `Type=simple`, or `oneshot` with `blocking = true` |
| `isSetupService` | A `systemd.services` value | bool; **internal** |
| `enabledServices` | `config` | `neo.services` entries with `enabled = true`; **internal** |
| `getAllContainers` | `config` | List of `{ service, container, image, unit }` for enabled services whose `docker-<c>` is in `systemdUnits`; **internal** (docker updater) |
| `planServiceTargets` | `{ services, exclude ? [ "dnsmasq" "neo-web" "neo-bootstrap" "swag-certificate" "swag-patcher" "nginx" ] }` | `neo-<service>.target` plan; **internal** |

**Changed 2026-11 (plugins):** `mkPostgresSidecar` / `mkRedisSidecar` used to put the sidecar on the shared `internal` network when `network` was not given. Now it joins its service's network, like every other container of the service. A plugin whose app container is still on `internal` and that relied on that default passes `network = "internal";` (or moves the app to its service network, the better fix).

List every setup unit in the service's `systemdUnits` (`extraUnits` or `mkSystemdUnits`). An assertion fails evaluation for setup units that are not listed in an enabled service's `systemdUnits`, so define them inside `mkIf cfg.enabled`.

### Docker networks: `lib.neo.docker`

Each service runs on its own network, so containers of different services cannot reach each other (design: [design/network-isolation.md](design/network-isolation.md)). Every container whose `docker-<container>` unit is in an enabled service's `systemdUnits` (all containers of `mkContainerDefinitions`) is on `app-<service>` by default, so most containers set no `networks`. The default is a low-priority value: a `networks` list a module sets replaces it. A container with a link (`mkLink`) or host access (`mkHostAccess`) keeps its service network: Neo adds it first, also when another module (a plugin) adds the link to a container it does not own. Naming it again is harmless (each network is passed once). `neo-docker-network` creates every network a container names and removes empty ones no one declares. SWAG joins `app-<service>` of every proxied service on its own.

| Name | Arguments | Returns |
|------|-----------|---------|
| `docker.serviceNetwork` | Service name (`plugin.name "<service>"` in plugins) | `"app-<service>"`: every container of the service is there by default; name it when the container also joins other networks |
| `docker.mkLink` | `{ name, containers }` | Module fragment for `mkMerge`: network `link-<name>` joined by exactly `containers` (any service, core or plugin), after their own network. For endpoints only reachable inside Docker; prefer the other app's public URL. Works with the VPN on or off: for a VPN-routed member gluetun joins the link under the member's name |
| `docker.mkHostAccess` | Container name | Module fragment: the container joins `neo-host` and reaches host services (bound to `127.0.0.1` with `mkDockerToLocalhostForward`, or all interfaces) as `host.docker.internal`. Only the `neo-host` bridge may connect to host ports. For a VPN-routed container gluetun joins `neo-host` instead (every routed container then reaches host services) |
| `docker.sharedNetwork` | | `"internal"`: the shared network of plugins written before service networks; SWAG is on it, everything on it reaches everything else on it |
| `docker.hostNetwork`, `hostSubnet`, `hostGateway`, `hostAlias` | | `"neo-host"`, `172.31.255.0/24`, `172.31.255.1`, the `--add-host` option for `host.docker.internal` |
| `docker.addressPool` | | `172.16.0.0/12`: the pool every Docker network takes its /24 from (for apps that must trust the reverse proxy's address) |
| `docker.containerNetworks`, `usedNetworks`, `containerService`, `unitContainers`, `networkName`, `isCreatedNetwork`, `serviceNetworkPriority` | | Readers for checks and tooling; **internal** |
| `config.neo.core.docker.networks.<name>` | `{ internal ? false, subnet ? null, gateway ? null, bridgeName ? null }` | Flags of a network (`internal` = no route to the internet); **internal** |

```nix
virtualisation.oci-containers.containers.${name} = {
  image = cfg.containers.${name};   # on app-${name} by default
};
# A link keeps both containers on their service networks:
lib.neo.docker.mkLink { name = "${name}-immich"; containers = ["${name}-web" "immich-server"]; }
```

**VPN.** A container with `vpn.enabled` runs in gluetun's network namespace (`networks = ["container:vpn"]`) and has no networks of its own. gluetun stands in for it, answering for its name on each network it would be on: its service network, the `vpn.networks` of its service (`internal` for old plugins), every link it is a member of, and `neo-host` with `mkHostAccess`. So names, links and SWAG work the same with the VPN on or off; declare networks and links as if there were no VPN. The price, by choice: all routed containers share one namespace and reach each other on `localhost`. `lib.neo.vpnRoutedContainers config` lists the routed containers. App metrics of a routed container are scraped through gluetun automatically.

### Directories and files

| Function | Arguments | Returns |
|----------|-----------|---------|
| `neo.core.containerDirs.<container>` | option: list of entries as for `mkEnsureDirs` | The container's host directories, created when missing at the start of `docker-<container>`, before the rest of its `preStart`. Lists from several modules add up; the Postgres/Redis sidecars add their data directory here |
| `mkEnsureDirs` | `config: dirs:`; each entry is a path string or `{ dirPath, mode ? "0755", user ? uid, group ? gid }` | Shell snippet that creates each missing directory with that owner and mode. For `system.activationScripts` or a host unit; containers use `containerDirs` |
| `mkActivationScriptForDir` | `config: { dirPath, mode ? "0755", user ? toString config.neo.core.uid, group ? toString config.neo.core.gid }` | Shell snippet for one directory (only acts if it does not exist) |
| `mkActivationScriptForFile` | `config: { filePath, content, mode ? "0644", user ? uid, group ? gid }` | Shell snippet that creates the parent dir and **overwrites** the file with `content` on every run |

```nix
neo.core.containerDirs.myapp = [
  "${appdata}/config"
  {dirPath = "${appdata}/db"; user = "999"; group = "999";}
];
# Runs after the directories exist.
systemd.services.docker-myapp.preStart = lib.neo.mkActivationScriptForFile config {
  filePath = "${appdata}/config/settings.json";
  content = builtins.toJSON {port = cfg.port;};
};
```

### Reverse proxy (SWAG, tinyauth)

| Function | Arguments | Returns |
|----------|-----------|---------|
| `mkSubdomainProxyConf` | `{ config, cfg, upstream ? null, port ? null, proto ? "http", proxyPass ? null, maxBodySize ? "0", auth ? true, includeResolver ? (proxyPass == null), geo ? true, serverExtra ? "", locationExtra ? "", extraLocations ? "" }`. Give `upstream` + `port`, or `proxyPass` (full URL). `maxBodySize = null` omits `client_max_body_size`; `"0"` is unlimited | Full nginx `server { … }` block for `<subdomain>.*` with listen, SSL, geo, `proxy.conf`, resolver and tinyauth |
| `mkSwagServer` | `{ cfg, maxBodySize ? "0", geo ? true, extra ? "", body }`. `extra`: more server-level directives; `body`: the locations | The `server { … }` wrapper, for a vhost that needs its own locations |
| `swagUpstream` | `{ app, port, proto ? "http", webSocket ? false, proxyConf ? !webSocket, timeout ? null, extra ? "" }`. `extra` goes before `proxy_pass` and must not set a header from `proxyConfHeaders` while `proxyConf` is on (assert); `proxyConf = false` is for a location that sets its own headers. `webSocket = true` writes the WebSocket and forwarded headers itself (no proxy.conf), so `timeout = "1d"` can keep long-lived connections open past proxy.conf's 240 s | Lines of a location body that proxy to a container |
| `publicHost`, `publicUrl` | `config: cfg:` | `<subdomain>.<domain>` / `https://<subdomain>.<domain>` of a service, or null until both are set. `customDomains` are not considered |
| `customDomainRedirects` | `{ domain, customDomain, authEnabled }` | True when a custom domain redirects instead of serving the app: whenever login is on (tinyauth checks the app's own address and sends the browser there after the login, also for names below the SWAG domain) |
| `mkCustomDomainSiteConf` | `{ domain, subdomain, customDomain, redirect }` | SWAG `site-confs/<customDomain>.conf`: port 80 → HTTPS; HTTPS answers `307 https://<subdomain>.<domain>$request_uri` before any auth (`redirect`), or proxies to the app's vhost. SWAG writes one per custom domain |
| `authBlock` | `config: cfg:` | Location-level tinyauth include, or `""` when `cfg.auth.enabled` is false or tinyauth is off |
| `authLocations` | `config: cfg:` | Server-level `/tinyauth` include, or `""` |
| `getProxiedServices` | `config` | Enabled services with a non-null `subdomain` |
| `serviceProxyConf` | `config: cfg:` | The vhost SWAG writes for a service: `proxyConf`, else the one `proxyTo` builds, else null; **internal** |
| `mkTinyauthServerConf config` | | Contents of `neo-tinyauth-server.conf` (the location snippet is SWAG's stock `tinyauth-location.conf`); **internal** |
| `listenHttpsConf`, `httpsListenInclude`, `httpsProxyProtocolContainerPort` (8443), `errorPagesConf`, `realIpConf` | | Listener snippets behind `listen-https.conf`; **internal** |
| `swagHttpIncludesConf` | | `site-confs/00-neo-http.conf`: http-context includes (`conf.d/*.conf`, `dbip.conf`, `ingress-maps.conf`), so SWAG's `nginx.conf` stays stock; **internal** |
| `mkGeoFieldOptions { inherits ? null }` | `inherits = { from; label; }` makes each field a `fromModule` inherited option of `<from>.<field>` | The five geo list options (countries, continents, IP ranges) of `neo.access.defaultGeo` and each app's `geo`; **internal** |
| `mkDbipConf { defaultGeo, services }`, `mkGeoMapsConf`, `geoPolicies`, `geoIpOverlap` | `services`: the proxied services (`subdomain`, `customDomains`, `geo`) | `nginx/dbip.conf`: the `geoip2` block and one policy per distinct geo (p0 = `defaultGeo`), picked by `$host`; **internal** |
| `geoAccessInclude`, `geoAccessConf` | | Server-context geo allow/deny snippets that read the policy's variables; **internal** |
| `ingressVariants`, `ingressChoiceLabels`, `mkIngressMapsConf { services, netbirdRanges ? [], forceWebPort ? null }`, `ingressAccessConf` | | Per-service ingress maps; **internal** |

### Hermes skills

| Function | Arguments | Returns |
|----------|-----------|---------|
| `mkServiceSkill` | `{ service, config ? null, cfg ? config.neo.services.${service}, description, body, domain ? swag domain from config, name ? "neo-${service}", category ? "neo", tags ? ["neo" service], title ? null, includeCredentialsFooter ? true, references ? {}, scripts ? {} }` | Value for `skill.conf`: `{ name, description, category, tags, references, scripts, content }` |
| `mkSkillMd` | `{ name, description, body, category ? "neo", tags ? [], version ? "1.0.0", platforms ? ["linux"], requiresToolsets ? ["terminal"], cfg ? null, domain ? null, service ? null, title ? null, includeCredentialsFooter ? true, includeDerived ? true }` | Complete `SKILL.md` text (frontmatter, derived sections, body, footer) |
| `mkSkillDerivedSection` | `{ cfg ? null, domain ? null, service ? null }` | "About" + "Live config" + ops cheatsheet markdown |
| `skillPublicUrl` | `{ subdomain, domain }` | `https://<subdomain>.<domain>` or a placeholder |
| `skillCredentialsFooter` | | Generic credentials section (string) |
| `getSkillServices` | `config` | Enabled services with `skill.enabled` and a `skill.conf`; **internal** |

`references` and `scripts` map file names to contents, written as `references/<name>.md` and `scripts/<name>` next to the skill.

### Standard app telemetry: `lib.neo.grafana.app`, `lib.neo.monitoring.appAlerts`

Dashboard sections and alert rules over the standard `neo_app_*` metrics and JSON logs ([APP-TELEMETRY.md](APP-TELEMETRY.md); Python/Node helpers in `templates/plugin/telemetry/`).

| Helper | Arguments | Result |
|--------|-----------|--------|
| `grafana.app.web` | `service` | Requests, visitors, 5xx, response time, top pages, 404s (SWAG, no app code) |
| `grafana.app.beacon` | `service` | Browser events `GET /_e/<event>/…` from the access log |
| `grafana.app.logins` | `service` | Sign-ins, failures, active users |
| `grafana.app.features` | `service` | Feature use (`neo_app_feature_used_total`) |
| `grafana.app.llm` | `service` | Uncached / cached / output tokens, cache hit rate, cost, failures, latency, tokens by feature |
| `grafana.app.jobs` | `service` | Last success per job, runs by status |
| `grafana.app.errors` | `service`, `containers`, `units ? []` (host units, e.g. a timer's service), `filter ? null`, `metrics ? true` | Error log lines (JSON `level`, or `filter`), `neo_app_errors_total`, the lines |
| `monitoring.appAlerts` | `service`, `label`, `containers ? []`, `units ? []`, `errorFilter ? null`, `errorThreshold ? 10`, `llm ? false`, `logins ? false`, `jobs ? {}`, `data ? {}` | Attrset for `neo.monitoring.apps.<svc>.alerts`: `errors`, `llm-failing`, `llm-auth`, `login-failures`, `job-<name>` and `job-<name>-missing`, `data-<source>` and `data-<source>-missing` (too old for 15 min; no success on any server for the limit, at least 6 h) |

Each section is a list of panels starting with a row: `panels = with lib.neo.grafana.app; features {service = name;} ++ llm {service = name;} ++ errors {service = name; containers = [name];};`

### Metrics and dashboards: `lib.neo.grafana`

An app declares what it exports, how to show it and when to alert in `neo.monitoring.apps.<service>` (`nix/modules/core/monitoring.nix`); only entries whose service is enabled on the machine count (`enabled` defaults to `neo.services.<service>.enabled`). The monitoring agent on that machine scrapes the endpoints and sends the dashboards to the Monitoring server, which shows them read-only in the **Apps** folder: the server needs neither the app nor the plugin. Example: `nix/services/immich/monitoring.nix`.

```nix
neo.monitoring.apps.${name} = {
  metrics.main = { container = name; port = 9090; };          # or address = "127.0.0.1:9100";
  dashboards.overview = {
    title = "MyApp";
    panels = with lib.neo.grafana; [
      (stat { title = "Users"; w = 6; h = 4; targets = [(pq "max(myapp_users{${appSelector name}})" "")]; })
      (timeseries { title = "Requests"; targets = [(pq "sum(rate(myapp_requests_total{${appSelector name}}[$__rate_interval]))" "requests")]; unit = "reqps"; })
    ];
  };
};
# Turn the app's exporter on only while it is scraped:
virtualisation.oci-containers.containers.${name}.environment = lib.mkIf config.neo.monitoring.collecting { METRICS = "true"; };
```

A panel takes any number of `targets`; they get the query letters A … Z, AA, AB, … (`lib.neo.grafana.refId i`) in order.

| `metrics.<scrape>` field | Default | Meaning |
|---|---|---|
| `container` + `port` | | Container (use `plugin.name`) and port; found on `network` |
| `network` | `null` | Docker network the agent reaches the container on; `null` = the container's first network |
| `address` | | `host:port` instead, for services outside Docker |
| `path`, `scheme`, `interval` | `/metrics`, `http`, `30s` | |
| `relabel` | `[]` | Metric relabel rules `{ sourceLabels ? ["__name__"], regex, targetLabel, replacement ? "$1", action ? "replace" }` (`keep`, `drop`, `labeldrop`, `labelkeep`), e.g. to turn `app_jobs_upload_total` into `app_jobs_total{task="upload"}` |
| `params` | `{}` | URL query parameters, `attrsOf (listOf str)` (multi-target exporters: `{ target = ["db:5432"]; }`) |
| `auth` | `"none"` | `"bearer"` (Authorization: Bearer `token`) or `"basic"` (`username`, password `token`) |
| `username` | `"neo-metrics"` | Basic-auth user |
| `token` | the app's `scrapeToken` | Credential; may be a secret placeholder: it only reaches the agent's rendered env file, never `config.alloy` (assertion) |
| `headers` | `{}` | Extra request headers, not secret (`{ "X-Forwarded-Proto" = "https"; }`) |

Every scraped series gets `service`, `scrape` (the endpoint's name), `host` and `job = "app/<service>"`. Container numbers (`container_*{name}`) and logs (`{job="journal", unit="docker-<container>.service"}`) exist for every app without declaring anything.

| `neo.monitoring.apps.<service>` field | Meaning |
|---|---|
| `scrapeToken` | Read-only. A 64-hex secret per app, derived (`lib.neo.secrets.sha256`) from one key the machine generates itself (`neo.core.secrets.generated.metrics`); the operator never sets it. Give it to the app through `neo.core.secrets.containerEnv` or a secrets template, gated on `collecting`; the scrape uses it by default |
| `uptimePath` | Path the uptime check calls instead of `/` (null: `/`). A health path the app answers itself; behind the login it must be in `auth.publicPaths`. Only 2xx counts as up there |
| `hidePaths` | Paths SWAG answers with 404 on the app's sites: exact (`"/metrics"` → `location = /metrics`) or a prefix (`"^~ /admin/"`). For metrics served on the public port. Always applies, also without an agent |

`lib.neo.monitoring`: `nameToLabels regex labels name` (relabel rules that turn parts of a metric name into labels, see Immich), `dropOtelScope` (drops `otel_scope_*` labels and `target_info`), `hidePathLocations paths` (the nginx lines `hidePaths` produces).

| `alerts.<id>` field | Default | Meaning |
|---|---|---|
| `title` | | Alert name in Grafana and in the assistant's message ("GPS feed stale") |
| `expr` | | Query evaluated every minute: PromQL, or a LogQL metric query with `datasource = "loki"`. Each series is one alert; keep `host` and the labels the summary uses. Filter with `alertSelector "<service>"` (no `$host` in rules) |
| `datasource` | `"prometheus"` | `"prometheus"` or `"loki"` |
| `above` / `below` | fire above 0 | Threshold on the last value; set one of them |
| `recover` | `null` | A firing alert ends only below this (with `above`) or above it (with `below`): Grafana's recovery threshold, against counts that hover around the threshold and fire/resolve every minute. Must lie on the normal side of the threshold |
| `for` | `"5m"` | How long the condition holds before it fires (`"0s"` at once) |
| `severity` | `"warning"` | `info`, `warning`, `critical` |
| `summary` | | Plain message for the owner; Go template with `{{ $labels.host }}`, `{{ $values.B.Value }}` |
| `noData` | `"ok"` | `"alerting"` or `"nodata"`. Prefer `"ok"`: a restart or a move to another server leaves no data for a while. When silence is the problem (a feed that stopped), add a second rule with `absent_over_time(<metric>{…}[6h])`, like `appAlerts` does |
| `labels` | `{}` | Extra labels; `service` and `severity` are set |

App alert rules land read-only in the **Apps** folder, one rule group per app (uid `app-<service>-<id>`), and go through the same notification policy as Neo's own (the assistant, when Monitoring alerts are on). Like dashboards, the agent of the machine running the app sends them to the server, so the server needs neither app nor plugin.

```nix
neo.monitoring.apps.${name}.alerts.stale = {
  title = "MyApp feed stale";
  expr = ''max by (host) (time() - myapp_last_poll_timestamp_seconds{${lib.neo.grafana.alertSelector name}})'';
  above = 300;
  summary = "MyApp on {{ $labels.host }} got no data for {{ humanizeDuration $values.B.Value }}.";
};
neo.monitoring.apps.${name}.alerts.errors = {
  title = "MyApp logs errors";
  datasource = "loki";
  expr = ''sum by (host) (count_over_time({job="journal", unit="docker-${name}.service"} |~ `(?i)\berror\b` [10m]))'';
  above = 5;
  for = "0s";
  summary = "{{ printf \"%.0f\" $values.B.Value }} errors from MyApp on {{ $labels.host }} in 10 minutes.";
};
```

| `dashboards.<id>` field | Default | Meaning |
|---|---|---|
| `title`, `description` | | |
| `panels` | `[]` | Panels from the helpers below |
| `variables` | `[]` | More template variables; `host` (servers that report the service) is always first |
| `time` | `"now-24h"` | Default range |
| `json` | `null` | Path of a Grafana JSON model instead of `panels` (e.g. exported from Grafana) |

Neo sets the uid (`app-<service>-<id>`), tags and the `host` variable. Filter every query with `appSelector "<service>"` (`service="<service>", host=~"$host"`).

| `lib.neo.grafana` | Arguments | Returns |
|---|---|---|
| `pq` / `pqInstant` | `expr legend` | Prometheus query target (range / instant table) |
| `lq` / `lqLegend` / `instantLoki` | `expr` / `expr legend` / `expr legend` | Loki query target (range / range with legend / instant with legend) |
| `timeseries`, `bars`, `stat`, `bargauge`, `table`, `stateTimeline`, `logs` | `{ title, targets, w ? 12, h ? 8, gridPos ? null, unit, min, max, decimals, thresholds, mappings, description, options, custom, overrides, transformations, datasource, interval ? "1m", noValue }` | Panel; without `gridPos` it is placed automatically (24 columns, left to right). `interval` is the shortest `$__interval` (`bars`: 5m), so `increase(x[$__interval])` always sees two samples; `noValue` replaces "No data". A `bargauge` runs Prometheus targets as instant queries, and Loki targets as range queries reduced to one sorted row per series |
| `panel` | same plus `type` | Any other panel type |
| `text` | `{ content, title ? "", w ? 24, h ? 3 }` | Markdown panel |
| `row` | `title y` (`y = null` in automatic layout) | Section header |
| `dashboard` | `{ uid, title, panels, variables, time, refresh, links, tags, description }` | Dashboard model (Neo's own; apps use `neo.monitoring.apps`) |
| `queryVar` | `{ name, label, query, datasource ? prom, multi ? true, includeAll ? true }` | Template variable |
| `appSelector` | `service` | `service="<service>", host=~"$host"` |
| `alertSelector` | `service` | `service="<service>"` (alert rules have no `$host`) |
| `alertRule` | `{ uid, title, expr, summary, datasource, above, below, recover, for, severity, noData, labels }` | One Grafana alert rule (provisioning format); apps use `neo.monitoring.apps.<service>.alerts` |
| `thresholds` | `base steps`, e.g. `thresholds "red" { orange = 50; green = 90; }` | Thresholds: `base` below the lowest value, then each colour from its value up |
| `redAt` | `value` | Green, red from `value` up (`redAt 1` for error counts) |
| `thresholdsGreenRed` | `steps` | Thresholds starting green; `steps = [{ color; value; }]` |
| `twoStates` | `off on` | Value mapping 0 = `off` (red), 1 = `on` (green) |
| `upDown` | | `twoStates "Down" "Up"` |
| `runningStat` | `{ service, description, scrape ? null }` | 4×4 "Running" stat: `min(up{…})` of the service (one `scrape` only when given), Down/Up colours |
| `containerPanels` | `match`, e.g. `''name=~"immich-.*"''` | Processor and Memory timeseries of the matching containers on the chosen servers |
| `prom`, `loki`, `pos x y w h`, `layout`, `hostVar` | | Datasource refs, a fixed gridPos, the layout pass, a server variable |

### Web UI metadata: `lib.neo.ui`

| Function / value | Arguments | Returns |
|------------------|-----------|---------|
| `ui.mkUi` | `{ group, label, summary, choiceLabels, visibleWhen, widget, choices, keysFrom, modes, save, emptyHint, entryLabel, choiceEmptyHint, catalog, oauth }`, all optional | `ui` attrset (null fields dropped) for `mkOption { ui = …; }` |
| `ui.mkGroup` | `{ id, label, description ? null, icon ? null, rank ? 100 }`; `icon` is a path or URL | Collapsible section; the option and everything below it render there |
| `ui.groups.access` / `geo` / `assistant` / `advanced` | | Built-in groups (ranks 100 / 110 / 200 / 300) used by the generated option sets (`geo`: Geo & IP filter, `neo.access.defaultGeo` and each app's `geo`) |
| `ui.icons.<name>` | | Path to a built-in SVG: `camera`, `cpu`, `folder`, `git`, `globe`, `key`, `lock`, `mail`, `map`, `shield`, `sparkles`, `wrench` |
| `ui.mkKeysFrom` | `{ option, extract ? "identity" }`; `extract` is `"identity"` or `"beforeColon"` | Makes an attrsOf's keys follow another sibling option |
| `ui.mkMode` | `{ id, label, active ? [], listLabel ? null, hintEmpty ? null, hintFilled ? null, badge ? null }` | One mode for `modes` (the `exclusiveListPair` widget) |
| `ui.mkSave` | `{ pruneEmptyEntries ? false, omitIfEmpty ? false }` | Save rules for `save` |
| `ui.mkOauth` | `{ script, runAs ? null, env ? {} }` | OAuth action for the `providerAuth` widget |

`mkUi` fields:

| Field | Meaning |
|-------|---------|
| `group` | Section (`ui.groups.*` or `ui.mkGroup`). Ungrouped options render in the always-open General section |
| `label` | Display name (default: humanized option name) |
| `summary = true` | Show the value as a chip on the collapsed group header |
| `choiceLabels` | Display names for enum / choice values, e.g. `{ web = "Internet"; }` |
| `visibleWhen` | `"enabled"` hides the field while that sibling bool is false (or that sibling string is empty); `"type=entra"` hides it unless the sibling equals the value; `"format=files,encrypted"` unless it equals one of them. Works inside attrsOf entries too |
| `choices` | On a `listOf str`: a list (`["a" "b"]`) for a checkbox grid, or a provider name. Provider today: `"authApps"` (enabled services with tinyauth auth) |
| `keysFrom` | From `ui.mkKeysFrom` |
| `widget` | `exclusiveListPair`, `hostDevices`, `pluginList`, `primaryItemList`, `providerAuth`, `proxyRouteList` (see [web-ui-options.md](design/web-ui-options.md#uiwidget-composite-editors)) |
| `emptyHint`, `entryLabel`, `choiceEmptyHint`, `modes`, `save`, `catalog`, `oauth` | Widget-specific inputs |

Rank bands for the top level of `neo.services.<name>` (siblings only; inside a submodule start again at 0, 10, 20, …):

| Rank | Option |
|------|--------|
| 0 | `enabled` |
| 10–89 | Service-specific |
| 100 / 105 / 120 / 130 | `subdomain` / `ingress` / `auth` / `customDomains` |
| 110 | `vpn` |
| 200 | `skill` |
| 300 | `containers` |

Do not add per-service code to the web UI. If the generic form is not enough, a new widget goes into Neo itself (see [web-ui-options.md](design/web-ui-options.md#adding-a-new-special-ui-checklist)).

### Fill-assist helpers

| Function / value | Arguments | Returns |
|------------------|-----------|---------|
| `mkHelper` | `{ id, kind, script, label ? "Generate", description ? "", apply ? "set", inputs ? [] }`. `kind` is `"button"` (no inputs) or `"form"` (needs `inputs`: list of `{ name, type, label, required, placeholder }`, `type` e.g. `"str"`, `"password"`). `apply` is `"set"` or `"append"`. `script` is a path to a bash script that reads the form as JSON on stdin and prints the value on stdout | Helper for `mkOption { helper = …; }` |
| `helpers.randomToken` | | Button: 32 random bytes as hex |
| `helpers.randomToken32Hex` | | Button: 16 random bytes as 32 hex characters |
| `helpers.randomKeyBase64` | | Button: 32 random bytes, base64 |
| `helpers.bcryptUser` | | Form (username, password): `user:bcrypt-hash` line |
| `helpers.mkpasswdSha512` | | Form (password): SHA-512 crypt hash |

### Host access: firewall, sudo, SSH, git

| Function / value | Arguments | Returns |
|------------------|-----------|---------|
| `mkDockerToLocalhostForward` | A port or list of ports | NixOS config (`mkIf`) with iptables DNAT from the `neo-host` bridge, so SWAG (and containers with `docker.mkHostAccess`) reach `host.docker.internal:<port>` on a service bound to `127.0.0.1`. Merge with `lib.mkMerge` |
| `mkSudoExtraRules` | `{ users ? [], groups ? [], runAs ? null, commands ? [], all ? false, options ? ["NOPASSWD" "SETENV"] }`. Each command is `{ package, name, options?, pname? }` or `{ command, options? }`. `runAs` is a string | Value for `security.sudo.extraRules` |
| `mkSudoCommand` | `{ package, name, options ? defaultSudoCommandOptions, pname ? package.pname }` | The four path forms sudo may see for one binary |
| `defaultSudoCommandOptions` | | `["NOPASSWD" "SETENV"]` |
| `mkSshKeyScript` | `pkgs: { name, path, owner, group, comment, mode ? "600", dirMode ? "700", requireDir ? null }` | Package with a `<name> [ensure\|rotate]` script that creates an ed25519 key |
| `defaultHomeserverSshKey` | | `/home/homeserver/.ssh/id_ed25519` |
| `gitSshKey` | | `/var/lib/neo/git/id_ed25519` (machine git key) |

```nix
security.sudo.extraRules = lib.neo.mkSudoExtraRules {
  users = ["homeserver"];
  commands = [{package = pkgs.systemd; name = "systemctl";}];
};

# A local user that clones or pushes with the machine git identity:
neo.core.git.users = ["myapp"];
```

Never hand-roll sudo path lists or per-service SSH/git config. Host services that must be reachable from outside need `networking.firewall.allowedTCPPorts` / `allowedUDPPorts`; web traffic always goes through SWAG instead.

### DNS, VPN and other readers

| Function | Arguments | Returns |
|----------|-----------|---------|
| `getVpnServices` | `config` | Enabled services with `vpn.enabled` |
| `getDockerNetworkServices` | `config` | Enabled services with non-empty `vpn.networks` |
| `localDnsNames` | `{ domain, onlySubdomains ? true, subdomains ? [], customDomains ? [], proxyPassDomains ? [] }` | FQDNs served by local DNS; **internal** |
| `localDnsNamesFromConfig` | `config` | Same, from the current config; **internal** |
| `splitDnsActive` | `config` | bool: Tailscale split DNS is on |
| `privateHostnameDnsActive` | `config` | bool: service names resolve to a private address (Pi-hole with `localIP`, or split DNS) |
| `piholeDnsPublishPorts` | `{ splitDnsActive, localIP }` | Docker port specs for Pi-hole; **internal** |
| `mkUpdaterPaths` | appdata path | `{ stateDir, dockerHistoryDir, systemHistoryDir, dockerLast, systemLast }`; **internal** |
| `mkUpdaterHistoryDirs` | `config`, list of paths | Activation script creating update history directories (`0775`, `homeserver`); **internal** |
| `hermesProviderIds`, `hermesProviderCatalog`, `mkHermesLlmEnv { provider ? null, apiKey ? null }`, `mkNeoHermesAuth pkgs script`, `hermesCustomKeyEnv` | | Hermes LLM provider catalog and helpers; **internal** |
