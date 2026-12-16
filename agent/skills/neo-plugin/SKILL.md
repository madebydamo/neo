---
name: neo-plugin
description: Write, port or debug a plugin for Neo, the NixOS homeserver (github:madebydamo/neo). Use when a repo imports inputs.neo.flakeModules.plugin or defines neoPlugin.modules, when asked to "turn this project into a Neo plugin" or "add a service to a Neo plugin", or when working with lib.neo helpers (mkReverseProxyOptions, mkContainerDefinitions, mkServiceMeta, mkSetupService, mkSecretOption), plugin.name prefixes, or the neo-plugin-instances check.
---

# Neo plugin development

A Neo plugin is a Nix flake that adds services (or plain NixOS config) to a Neo homeserver. Its services get Neo's HTTPS, login, web UI, updates, status, backups and AI assistant for free, as long as they follow Neo's shape. This skill is the map; the details live in Neo's own docs.

## 1. Read the Neo source your plugin builds against

Never guess Neo APIs from memory or from GitHub `master`. The plugin's `flake.lock` pins a Neo revision, and its source is in the Nix store:

```bash
NEO=$(nix flake archive --json 2>/dev/null | jq -r .inputs.neo.path)   # in the plugin repo; fetches the inputs
# Inside a Neo checkout: NEO=$PWD
# No Nix at hand: https://raw.githubusercontent.com/madebydamo/neo/master/<path>
```

No `$NEO/docs/PLUGIN-DEVELOPMENT.md`? The plugin pins a Neo from before these docs: run `nix flake update neo` (the host builds against its own, newer Neo anyway), or read them from GitHub.

Then read, in this order and only as far as the task needs:

| File | When |
|------|------|
| `$NEO/docs/PHILOSOPHY.md` | Always, once. The reasons behind every rule below; decide unclear cases by it |
| `$NEO/docs/PLUGIN-DEVELOPMENT.md` | Always. Layout, prefixes, dev loop, **the checklist**, annotated `option`/`default`/`swag`/`skills.nix`, other service shapes (native module, static site, self-built image), texts, guides, privacy map, verification |
| `$NEO/docs/LIB.md` | Looking up a `lib.neo` function's arguments or a `config.neo` value. Grep it, do not read it whole |
| `$NEO/templates/plugin/` | Starting point (`nix flake init -t github:madebydamo/neo#plugin`) |
| `$NEO/nix/services/<name>/` | A working example of a pattern: `vikunja` (native NixOS module in appdata), `paperless` (database sidecars, secrets, assertions), `syncthing` (setup unit, protocol ports), `nextcloud` (setup units), `backup` (timers) |
| `$NEO/nix/lib/*.nix` | The source of truth when the docs and a helper disagree |

If this skill and `$NEO` disagree, `$NEO` wins: it is the version the plugin builds against.

## 2. Workflow

**New plugin:** `nix flake init -t github:madebydamo/neo#plugin`, `git init && git add -A`, rename `example` (directory, module names, every `plugin.name "example"`), then work through the checklist in `PLUGIN-DEVELOPMENT.md` item by item.

**Turn an existing project into a plugin:** keep the project's own build (`perSystem.packages`), add the template's `modules/imports.nix` / `inputs.nix` / `nixos.nix`, add one `modules/services/<name>/` per service. Prefer the upstream OCI image or nixpkgs module; build an image only when there is none (`PLUGIN-DEVELOPMENT.md` → Other service shapes).

**Port an old plugin** (`flake.modules.nixos.*`, no prefixes): `PLUGIN-DEVELOPMENT.md` → Prefixes → "Porting an existing plugin".

**Every change:** `git add` new files → `nix fmt` → `nix flake check` → run it on Neo (section 4).

## 3. Rules that are easy to get wrong

Each one is enforced by a check or breaks something an operator relies on.

- **One file per concern, all auto-imported.** `modules/services/<svc>/{option,default,swag,skills,monitoring}.nix`, each defining `neoPlugin.modules.<svc>[-option|-swag|-skills|-monitoring]` (unique names). Never `imports = [ ./sibling.nix ]`. Files starting with `_` are skipped (helpers, data).
- **Every name through `plugin.name`.** `name = plugin.name "<svc>";` then use `name` for the `neo.services` key, containers, sidecars (`"${name}-db"`), units, appdata, subdomain, users, secret templates, guide ids and `service:` links. Titles get `${plugin.label}`. Core services (`swag`, `tinyauth`) keep their names. `nix flake check` (`neo-plugin-instances`) fails on any miss.
- **Once-per-machine parts.** A module that brings something shared by every copy cannot pass `neo-plugin-instances`: list it in `neoPlugin.checkExclude` (`PLUGIN-DEVELOPMENT.md` → Prefixes). Never for a name you could prefix.
- **Git sees only tracked files.** An untracked icon, script or module is silently missing. `git add` before every build.
- **All state in appdata.** `"${config.neo.core.volumes.appdata}/${name}"`, declared with `mkAppdata`, created with `neo.core.containerDirs.${name} = [ … ];` (or a tmpfiles rule). Never `/var/lib/<name>`, never `DynamicUser`/`StateDirectory`: native services run as `User`/`Group = "homeserver"` with `ReadWritePaths`.
- **Secrets never in the store.** Declare with `lib.neo.mkSecretOption` (+ `helper = lib.neo.helpers.randomToken`, + an assertion that it is set). Hand them over only via `neo.core.secrets.containerEnv.<container>` or `neo.core.secrets.templates`. Never in `environment`, a script, `/etc` or a hash computed at eval (`lib.neo.secrets.sha256`/`base64`/`jsonString` instead).
- **One front door.** Containers on the service network `app-<name>` (the default for containers of `mkContainerDefinitions`, also with a link or host access; a link to a core container keeps that container on its network too) (each service its own network; `internal` is the legacy shared one; cross-service calls via `lib.neo.docker.mkLink` or the public URL; declare networks and links as if there were no VPN: for a VPN-routed container gluetun joins them under its name), no published web ports, the vhost via `mkReverseProxyOptions { proxyTo.app = name; }` (a `swag.nix` with `lib.neo.mkSubdomainProxyConf` only for extra locations). In hand-written vhosts never re-set `Upgrade`/`Connection`/`proxy_*_timeout` (one duplicate takes down every vhost). Anything called without a browser login (health, API, mobile app, webhooks) goes in `auth.publicPaths`.
- **Access follows the defaults.** `ingress`, `auth.enabled`, the `geo` country/IP lists (from `mkReverseProxyOptions`) and `sso` (`lib.neo.mkSsoOption`, for an app that can sign in with OIDC through `neo.services.tinyauth.oidcClients`) follow the operator's Default access; pass `ingress` / `auth.enabled` to `mkReverseProxyOptions` only when the app must not follow. Name the app's own accounts in `mkServiceMeta { ownLogin = "…"; }` (null when it has none). A port opened outside SWAG (firewall or a published container port) needs `neo.exposure.ports.<id> = { port; protocol; label; service; login; }`.
- **Defaults from other settings** (server name, domain, the app's subdomain) use `lib.neo.mkInheritedOption { from = "core.hostname"; default = …; }`, never `nullOr` + "Empty uses …"; an empty value meaning "off" keeps `nullOr` with `ui.emptyMeans`.
- **Every unit listed.** `mkContainerDefinitions { ${name} = "<image:tag>"; extraUnits = [...]; timerUnits = [...]; }`, or `mkSystemdUnits` for native services. Post-start configuration is `lib.neo.mkSetupService`, listed in `extraUnits`.
- **Self-built images through Neo.** Build with the `nix2container` module argument (Neo's pin, no own input, no `dockerTools`), set it on the container as `neo.core.containerImages.${name} = nix2container.buildImage { inherit name; … }` inside `mkIf cfg.enabled`, list the container with `null` in `mkContainerDefinitions` and set no `image` (Neo sets it). No loader unit of your own: Neo loads it at each start and copies it before a switch stops anything (`PLUGIN-DEVELOPMENT.md` → Image built by the plugin; full example: `templates/plugin/modules/services/example-nginx`).
- **Everything under `config = lib.mkIf cfg.enabled { ... }`.**
- **Texts for non-technical operators.** `mkServiceMeta { tagline; description; notes; replaces; privacy; license; }` and option descriptions say what the person gets, in plain words; technical detail in `notes` or Nix comments; `ui.label` on non-obvious keys; plumbing in `ui.groups.advanced` or `internal = true`. Rules: `PLUGIN-DEVELOPMENT.md` → Texts for the web UI.
- **Be honest about licenses.** `license = { spdx; url; }` for the upstream project; `openSource = false` + `note` when the image contains closed code or the service needs a closed server.
- **Settings are API.** Every option is a key in operators' `settings.toml`; renaming or removing one breaks their evaluation. Add options, do not rename them.
- **Use the helper.** Sudo (`mkSudoExtraRules`), git (`neo.core.git.users`), host listeners (`127.0.0.1` + `mkDockerToLocalhostForward`), UI widgets (generic `ui` metadata; a new widget belongs in Neo, not the plugin).
- **Ship a `skills.nix`** (`mkServiceSkill`) so Neo's assistant can operate the service. Name only settings keys, units and paths that exist.
- **Changes only a server restart applies** raise the service's own trigger inside `mkIf cfg.enabled`: `neo.core.restart.triggers.${name} = { level = 2; reason = "…"; };` (raise by one, never lower; `onEnable = true` if even switching it on needs one). Kernel, NixOS release and Docker daemon settings need none. `PLUGIN-DEVELOPMENT.md` → Changes that need a restart.
- **Metrics, dashboards and alerts in `monitoring.nix`.** `neo.monitoring.apps.${name} = { metrics.<endpoint> = { container = name; port; }; dashboards.<id> = { title; panels = with lib.neo.grafana; [...]; }; alerts.<id> = { title; expr; above; for; summary; }; }` (`recover` = where a firing alert ends, for counts that hover around the threshold). Alert on what the owner must act on (feed stale, jobs failing, budget exceeded), filter with `lib.neo.grafana.alertSelector name`, keep `host` in the result, plain-words `summary`; `datasource = "loki"` for a LogQL metric query, when silence is the problem a second rule with `absent_over_time(<metric>{…}[6h])` (as `appAlerts` does), not `noData = "alerting"`, which fires on every restart or move. Filter every query with `lib.neo.grafana.appSelector name`; switch the app's exporter on only with `lib.mkIf config.neo.monitoring.collecting`. Credentials: `auth = "bearer"|"basic"` and give the app `config.neo.monitoring.apps.${name}.scrapeToken` via `neo.core.secrets.containerEnv` (generated per machine, no setting); metrics on the public port go in `hidePaths` (SWAG 404); behind the login set `uptimePath` to a health path in `auth.publicPaths`, so the uptime check sees the app and not only the login page. The agent of the machine running the plugin scrapes and sends the dashboard to the Monitoring server (read-only, folder Apps), so it works when Monitoring runs elsewhere. `PLUGIN-DEVELOPMENT.md` → Metrics and dashboards. **Standard telemetry** (`docs/APP-TELEMETRY.md`): JSON log lines with `level`, never swallowed errors; copy `templates/plugin/telemetry/{python/neo_telemetry.py,node/neo-telemetry.mjs}` unchanged for the `neo_app_*` metrics (AI calls/tokens incl. uncached, sign-ins, active users, features, errors, jobs, data freshness) on `$NEO_METRICS_PORT` 9464 (set only with `collecting`); dashboard from `lib.neo.grafana.app.{web,beacon,logins,features,llm,jobs,errors}` plus app-specific panels (`runningStat`, `containerPanels`, `thresholds`/`redAt`, `twoStates` in `lib.neo.grafana`), alerts from `lib.neo.monitoring.appAlerts` plus app-specific rules.

## 4. Verify

```bash
nix fmt && nix flake check                     # format + neo-plugin-instances
```

On a Neo VM (needs a Neo checkout; `PLUGIN-DEVELOPMENT.md` → Development loop): add `[core.plugins.<id>] url = "git+file:/abs/path/to/plugin"` and `[services.<name>] enabled = true` to its `settings.toml`, then `just launch`, then:

```bash
just exec 'systemctl is-active docker-<name> docker-swag docker-tinyauth'
just exec 'docker exec swag curl -sS -m 10 http://<name>:<port>/<health>'            # internal
just exec 'docker logs swag 2>&1 | grep -i emerg'                                     # must be empty
curl -sk -m 20 -w "\n%{http_code}\n" "https://<subdomain>.<domain>/<health>"          # 200 (publicPaths)
curl -sk -m 20 -D - -o /dev/null "https://<subdomain>.<domain>/"                      # 302 to tinyauth
```

Done means: units active, internal OK, public health 200, UI 302 to tinyauth, no SWAG `emerg`, and the service shows on the web UI's Services grid with icon, tagline and its units.

## 5. Errors and their fix

| Message (excerpt) | Fix |
|-------------------|-----|
| `This plugin cannot be added twice: these names do not go through plugin.name` | Replace the listed literals with `name` / `plugin.name "…"` |
| `images: … (the same image name in every copy …)` | Name self-built images with `plugin.name` (`nix2container.buildImage { name = plugin.name "<svc>"; }`) |
| `The option neo.core.images … has been removed` | Move the image to `neo.core.containerImages.<container>` inside `mkIf`, `null` in `mkContainerDefinitions`, drop the container's `image` |
| `neo.core.containerImages: two different images are named …` | Give each image its own `name` |
| `The option … containers.<c>.image has conflicting definition values` | A container with `neo.core.containerImages` sets no `image` of its own |
| `Setup units built with lib.neo.mkSetupService are not listed …` | Add the unit to `extraUnits` (or `mkSystemdUnits`) in `option.nix`, define it inside `mkIf cfg.enabled` |
| `a secret placeholder would be used literally in …` | Move the secret from `environment`/script to `neo.core.secrets.containerEnv` or `.templates` |
| `The option 'neo.services.<x>.<y>' does not exist` | Option renamed/removed, or the file declaring it is not `git add`ed |
| `does not support a prefix` / `still has modules that cannot take a prefix` (on the host) | The plugin has no `neoPlugin`, or still has `flake.modules.nixos.*` modules: port them to `neoPlugin.modules` |
| `attribute 'neo' missing` in the outer `{inputs, ...}:` function | `lib.neo` exists only inside NixOS modules; use `inputs.neo.lib.neo` outside |
| SWAG `emerg` / every site 502 or 426 / app 400 `Duplicate 'Host' header` | A hand-written vhost re-sets a header or timeout from `proxy.conf` (`lib.neo.proxyConfHeaders`); remove it |
| UI 200 instead of 302 | `auth.enabled = false` or the path matches a too-broad `publicPaths` regex |
