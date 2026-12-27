# Security policy

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's [private vulnerability reporting](https://github.com/madebydamo/neo/security/advisories/new) instead, and include:

- what an attacker can do, and from where (internet, home network, another app, a logged-in user)
- the steps or settings that reproduce it
- the Neo revision (Versioning page, or `flake.lock` in the config repository)

Remove passwords and tokens from logs and settings before you send them.

Neo is a small project. There is no guaranteed response time and no bug bounty.

## Supported versions

Fixes are made on `master` and backported to the `stable` channel. Servers with automatic updates get them with the next update.

## Scope

In scope are the Neo modules, the web UI, the `neo` CLI, backup and restore, and unsafe defaults. Please report vulnerabilities in the apps themselves to their projects.

The SSH key pair in `tools/` is public on purpose. It only opens the development VM.

The security design is described in [Architecture](docs/ARCHITECTURE.md), [network isolation](docs/design/network-isolation.md) and [secrets](docs/design/secrets.md).
