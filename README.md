<p align="center">
  <img src="cli/static/neo-icon.svg" alt="Neo logo: a house that hugs a cloud" width="140" />
</p>

<h1 align="center">Neo</h1>

<p align="center">
  <b>The cloud, but at home.</b><br>
  Your digital life on a machine you own.
</p>

<p align="center">
  <a href="https://github.com/madebydamo/neo/actions/workflows/check.yml?query=branch%3Amaster"><img src="https://github.com/madebydamo/neo/actions/workflows/check.yml/badge.svg?branch=master" alt="Checks on master" height="20" /></a>
  <a href="https://nixos.org"><img src="docs/images/badges/nixos.svg" alt="Built on NixOS" height="20" /></a>
  <a href="LICENSE"><img src="docs/images/badges/license.svg" alt="License: MIT" height="20" /></a>
  <a href="#installation"><img src="docs/images/badges/data-center.svg" alt="Data center: hallway closet" height="20" /></a>
</p>

Neo turns an x86-64 machine into a homeserver. You switch on apps such as Immich, Nextcloud, Vaultwarden or Home Assistant in a web UI, and Neo sets up HTTPS, logins, updates and backups for them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/services-dark.webp">
  <img src="docs/images/services-light.webp" alt="The Neo web UI: installed apps by category, with CPU, memory and disk use at the top">
</picture>

> If you can't host it and control it, you don't really own it. ([Louis Rossmann](https://www.youtube.com/watch?v=rk3snANxYMY))

## Features

- All settings of the system and the apps in one web UI, on desktop and phone
- HTTPS and, by default, a login page in front of every app, with users and groups
- Access per app: home network, Tailscale, NetBird or the internet
- A timeline of all changes, with rollback to earlier settings and systems
- Automatic updates of the system and the apps
- ZFS snapshots, and nightly backups to another machine or disk
- Restore onto new hardware from a git repository and a backup
- 18 step-by-step guides, from replacing Google Photos to blocking ads at home

<table>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.webp"><img src="docs/images/app-light.webp" alt="Settings page of Immich"></picture><br>App settings</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/versioning-dark.webp"><img src="docs/images/versioning-light.webp" alt="Timeline of settings and systems"></picture><br>Versioning</td>
  </tr>
  <tr>
    <td valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/guides-dark.webp"><img src="docs/images/guides-light.webp" alt="List of guides"></picture><br>Guides</td>
    <td valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/access-dark.webp"><img src="docs/images/access-light.webp" alt="Map of which app is reachable from which network"></picture><br>Access</td>
  </tr>
</table>

## Hermes

[Hermes](https://github.com/NousResearch/hermes-agent) is an AI agent that runs on the server and administers it. Neo gives it root access and a skill for every enabled app, so it knows how this server is set up. It can:

- set up and configure apps, and carry out the built-in guides
- find out why something does not work, and repair it
- check the server after every update, and roll back an app that broke
- run tasks on a schedule, and report to you

You talk to it in the web UI or on Telegram. Settings that it proposes in the web UI are saved only when you confirm them. Hermes is optional, and you choose the AI provider.

## Installation

You need:

- An x86-64 machine with at least 4 GB of memory. The installation erases its system disk.
- A domain name.
- A Linux computer with [Nix](https://nixos.org/download/) to install from.

```bash
nix run --extra-experimental-features "nix-command flakes" \
  github:madebydamo/neo#neo -- bootstrap ./myserver
```

The command asks for the server's address, the domain, a login and the disk, then installs Neo over SSH. Afterwards the web UI is at `https://neo.<your domain>`.

The [installation guide](docs/INSTALL.md) covers other ways to install, and servers [without a public IP address](docs/INSTALL.md#no-public-ip-streamproxy).

## Apps

| Category | Apps |
|---|---|
| Photos and TV | Immich, iSponsorBlockTV |
| Files and documents | Nextcloud, Collabora, Paperless, Syncthing, Filebrowser, Dufs, BentoPDF, ConvertX |
| Calendar, tasks and notes | RustiCal, Calino, iCal Sync, Vikunja, Docmost, Karakeep, Mealie |
| Home and location | Home Assistant, Dawarich |
| Passwords and login | Vaultwarden, Tinyauth, Authentik |
| Web | SearXNG, Firefox, Webtop, Change Detection, Pastebin |
| Development and automation | Gitea, Docker Registry, Activepieces, Hermes |
| Network | SWAG, Pi-hole, Tailscale, NetBird, NetBird Server, VPN (Gluetun), Rathole, Streamproxy, NTP, Postfix |
| Monitoring, backup and security | Grafana with Prometheus and Loki, Beszel, Backup, Backup Store, Security Scan |

Other apps can be added as [plugins](docs/PLUGINS.md). Jellyfin, Sonarr and Radarr are in [highsea.neo](https://github.com/madebydamo/highsea.neo).

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/traffic-dark.svg">
  <img src="docs/images/traffic-light.svg" alt="Your phone or laptop connects over HTTPS, directly or through a relay, to your server. The gateway decrypts, the login checks who you are, and then the app answers.">
</picture>

Neo is a [NixOS](https://nixos.org) flake. All settings are in one `settings.toml` in a git repository, and NixOS builds the whole system from it. Each app runs in its own network, behind one reverse proxy. Details are in [Architecture](docs/ARCHITECTURE.md).

## Limitations

- Neo runs on a single machine, without high availability.
- ARM is not supported.
- There is no commercial support.

## Documentation

- [Installation](docs/INSTALL.md)
- [Move or restore a server](docs/RESTORE.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Plugins](docs/PLUGINS.md) and [plugin development](docs/PLUGIN-DEVELOPMENT.md)
- [Command line](docs/CLI.md)

## Contributing

Bug reports and pull requests are welcome. [AGENTS.md](AGENTS.md) describes the development setup and the conventions. Please report security problems [in private](SECURITY.md).

## License

[MIT](LICENSE). The apps have their own licenses.
