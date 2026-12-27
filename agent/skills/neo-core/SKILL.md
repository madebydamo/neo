---
name: neo-core
description: Change Neo itself, the NixOS homeserver flake and Rust `neo` CLI/web UI (github:madebydamo/neo). Use when working in a Neo checkout (flake with nix/services, nix/lib, cli/, templates/homeserver) on a built-in service, lib.neo helper, web UI page or widget, secrets, backup/restore, disko/boot, Hermes assistant integration or guides, or when asked how Neo is designed. For plugins (separate flakes using neoPlugin.modules) use the neo-plugin skill; to operate or debug a running server over SSH use the neo-admin skill.
---

# Working on Neo

Neo is a NixOS homeserver for non-technical owners: `settings.toml` → `config.neo` → OCI containers and native services behind SWAG (HTTPS) and tinyauth (login), managed from a web UI served by the Rust `neo` CLI. This skill is the entry point; the repo's own docs are the source of truth.

## 1. Get the source and the rules

Work in a checkout of `github:madebydamo/neo` (`git clone https://github.com/madebydamo/neo`). Then read:

| File | When |
|------|------|
| `AGENTS.md` | Always, first. Repo map, `just` recipes, how to add a service, secrets, networks, the rules per area with links to their design docs, smoke test, don'ts |
| `docs/PHILOSOPHY.md` | Always, once. Why the rules exist; decide unclear cases by it |
| `docs/ARCHITECTURE.md` | Traffic, login and update model in plain words |
| `docs/PLUGIN-DEVELOPMENT.md`, `docs/LIB.md` | Anything touching `lib.neo` or the plugin interface (plugins are its public API) |
| `docs/design/<topic>.md` | Before changing that area: `secrets`, `backup-restore`, `restore-vm`, `plugin-instances`, `descriptions-and-guides`, `assistant-chat`, `web-ui-options`, `eval-latency`, `operation-locks`, `bootstrap`, `restart-required`, `network-isolation`, `monitoring` |
| `nix/services/<similar>/` | Before writing a service: copy the shape of the closest existing one |

## 2. Route the task

| Task | Start at | Must also |
|------|----------|-----------|
| New or changed built-in service | `AGENTS.md` → Add a service; `nix/services/<similar>/` | Texts per AGENTS.md option/service text rules; `skills.nix`; enable in `settings.toml`; VM smoke test |
| `lib.neo` helper | `nix/lib/<file>.nix` | Update `docs/LIB.md` (it claims to be complete); keep existing call sites and plugins working |
| Web UI page / option form | `cli/src/commands/web/`, `cli/templates/` | No service or option names in UI code: metadata on the option (`ui`, `rank`, `helper`); `nav_progress.js` for loading, `LockSpec` + `data-neo-lock` for mutations (`docs/design/operation-locks.md`), eval pool for evaluations (`docs/design/eval-latency.md`) |
| New composite editor | `docs/design/web-ui-options.md` → Adding a new special UI | Widget partial + JS + `*.test.js`, `just test-widgets`, document it in `web-ui-options.md` and `docs/LIB.md` |
| Settings write path | `settings::edit::apply_edit` | One write path for form, proposals and CLI; never a second one |
| Secrets | `docs/design/secrets.md`, `nix/modules/core/secrets.nix` | Never a secret in `environment`, `/etc`, scripts or eval-time hashes (`secret-leak` check) |
| Access, defaults, open ports | `docs/design/access-and-defaults.md`, `nix/modules/core/{access,exposure}.nix`, `cli/src/commands/web/routes/access.rs` | App `ingress` / `auth.enabled` / `sso` / `geo.<field>` follow `neo.access` (`defaultGeo`: country and IP lists, one nginx policy per distinct app geo in `nix/lib/reverseProxy/geo.nix`); a default from another setting is `lib.neo.mkInheritedOption`; every open port gets `neo.exposure.ports.<id>`; the Access page edits the defaults and each app's values through `/access/set` and the geo dialog through `/access/geo/set` (`field_of`, `ops_for`; `access_geo.rs` validates geo entries); checks `inherited-defaults`, `exposure-complete`, `geo-policies`, `geo-access` |
| Docker networks, container reachability | `docs/design/network-isolation.md`, `nix/lib/docker.nix`, `nix/modules/core/docker-network.nix` | Each service on `lib.neo.docker.serviceNetwork`; cross-service only via `mkLink` or the public URL; host services only from `neo-host` (`mkHostAccess`); keep `internal` for plugins; VPN-routed containers: gluetun stands in on their networks, links and `neo-host` (`vpn/default.nix`); `docker-network-isolation` and `vpn-networks` checks |
| Images built with Nix (`neo.core.containerImages`) | `docs/design/nix-images.md`, `nix/modules/core/images.nix`, `image-load.sh`, `image-preload.sh`, `image-cleanup.sh` | Bound per container, never by matching image strings. The preStart load is the guarantee, the pre-switch preload the uptime: the preload never fails a switch; loads never remove anything, only `neo-image-cleanup` after the switch does; check `nix-images` |
| Changes that need a server restart | `docs/design/restart-required.md`, `nix/modules/core/restart.nix`, `nix/services/system-updater/default.nix` | `neo-restart-required` detects kernel / boot options / stale dockerd itself; anything else raises its component's `neo.core.restart.triggers.<id>.level` inside `mkIf cfg.enabled` (never a global counter); updater restarts once per system and reasons and checks the next boot (`neo-restart-check`, `restart_check` in the run history, Hermes supervises after the restart); checks `restart-required`, `restart-check` |
| Backup / restore | `docs/design/backup-restore.md`, `nix/services/backup`, `nix/services/backup-store`, `cli/src/commands/restore/`, `cli/src/utils/backup/`, `cli/src/bin/neo-store-gate.rs` | Change the backup and restore sides together; a new remote command needs a gate rule (and a `--read-only` rule when `neo restore` sends it: a rescue from the store reads with such a key); update `docs/RESTORE.md` |
| Disko / boot loader | `nix/modules/disko/`, `core/base.nix` | `just test-disko-boot` (`just launch` never tests the boot loader); boot scripts must never fail a switch |
| Plugin interface | `nix/lib/plugin.nix`, `nix/output/plugin-flake-module.nix`, `templates/plugin` | The id/label rules exist in three places plus widget JS; keep them equal. Update `docs/PLUGIN-DEVELOPMENT.md` and the `neo-plugin` skill |
| Guide | `nix/guides/<id>/`, `AGENTS.md` → Guides, `docs/design/descriptions-and-guides.md` §3 | One outcome, real settings links, non-technical reader |
| Monitoring, app metrics, dashboards | `docs/design/monitoring.md`, `nix/services/monitoring{,-agent}`, `nix/modules/core/monitoring.nix`, `nix/lib/grafana.nix` | Labels and metric names are shared by the agent (`_alloy.nix`) and the dashboards: change both. App dashboards and alert rules via `neo.monitoring.apps` (`dashboards`, `alerts`), never by hand in Grafana; one `monitoring.nix` per app (exporter on via `collecting`, `scrapeToken` for credentials, `hidePaths` for public metrics paths, `uptimePath` for a health path behind the login). Our label is `scrape`, not `endpoint`. Provided dashboards stay read-only. A rule must never resolve because its data vanished, nor fire on every restart: no `noData = "alerting"` with `for = "0s"`; a count that hovers around the threshold gets `recover` (Grafana recovery threshold); compare with a list (`neo_monitoring_expected_host`) or add an `absent_over_time` rule. Extra host numbers go as `*.prom` into `neo.monitoring.textfileDir` |
| Assistant (Hermes) | `nix/services/hermes/`, `docs/design/assistant-chat.md` | Proposals write nothing until the user saves; secrets never pass through the agent |

## 3. Loop

1. `git add` new files (flakes only see tracked files).
2. `just launch` (rebuild + boot the QEMU VM), wait for `just exec 'echo up'`.
3. Smoke test from `AGENTS.md` → Live VM smoke test: unit active, internal curl from SWAG, public health 200, UI 302 to tinyauth, no SWAG `emerg`, other services' containers do not resolve. Web UI changes: `just web` and look at the page.
4. `just format && just check` (also `just test-widgets` for UI JS).
5. Commit in the repo style, one change per commit: `<area>: <what changed>` (`web:`, `nix:`, `docs:`, `cli:`, `guides:`, `hermes:`, `backup:`, `disko:`, a service name …), 100 characters or less, no `feat:`/`fix:`, no emoji, no full stop, no AI trailers. `just check-commits` checks it, CI too (`docs/design/ci.md`).

## 4. Keep agents and docs in sync

Neo's docs are written for coding agents as much as for people. When you change a rule, a helper signature, a check or an error message, update the doc that states it in the same commit: `AGENTS.md`, `docs/LIB.md`, `docs/PLUGIN-DEVELOPMENT.md`, and the skills in `agent/skills/` when they repeat it. Prefer a check (assertion, flake check, test) over a sentence in a doc.
