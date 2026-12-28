# Installation

Neo aims to be usable without a sysadmin background. **After setup, you mostly use the web UI.** This page covers getting the machine installed once; the command snippets below are the bootstrap steps—you will not live in the terminal day to day.

Two paths, a fallback when the laptop cannot build the system, and the way back after a dead machine:

| Path | When to use |
|------|-------------|
| **[A — Machine already runs NixOS](#path-a--machine-already-runs-nixos)** | Fresh or existing NixOS host you want to turn into Neo |
| **[B — Install from your laptop](#path-b--install-from-your-laptop-nixos-anywhere)** | Linux laptop that can build `x86_64-linux`; prepare config locally, install remotely with nixos-anywhere |
| **[Laptop cannot build](#when-the-laptop-cannot-build-mac-live-usb-or-wrong-architecture)** | Mac, architecture mismatch, or a live USB with too little disk — build **on the target** |
| **[Rebuild from the config repo](#rebuild-a-machine-from-its-config-repo)** | A machine died: reinstall a new one from its config repo with `neo restore` |

Also: [what you need](#what-you-need), [first login](#first-login), [minimal starter config](#minimal-starter-config), [sign-in with OAuth](#sign-in-with-oauth-optional), [disks (Disko)](#automatic-disk-layout-disko), [backups](#backups), [rebuild a machine](#rebuild-a-machine-from-its-config-repo), [no public IP](#no-public-ip-streamproxy), [per-service ingress](#per-service-ingress), [secrets and encryption](#secrets-and-encryption), [after install](#after-install), [learning links](#learning-links).

---

## What you need

**In plain terms:**

- A computer (or VPS) for the homeserver  
- A **domain name**  
- Either a **public IP** with ports **80 and 443** reachable, **or** access to a **streamproxy** on a public machine (see [below](#no-public-ip-streamproxy))  
- SSH access during install, using **your** SSH public key in `core.ssh.authorizedKeys`  

There is **no default Linux password**. After install, SSH as `homeserver@…` (for `neo`) or `admin@…` with the key you put in settings. Both users share `core.hashedLinuxPassword` when you set one (console/sudo).

**You do not need:** to learn Docker Compose, hand-write Nginx configs, or open lots of ports. Only web traffic (80/443) is required from the outside.

---

## Path A — Machine already runs NixOS

### Prerequisites

- Minimal **NixOS** with network and **SSH** (public key preferred)  
- About **2+ cores and 4+ GB RAM** for several services (more for heavy media)  
- Domain DNS pointing at this host’s public IP (if not using streamproxy)  

Disk partitioning is already done on a normal install. Automatic wipe/format ([Disko](#automatic-disk-layout-disko)) is for Path B / reinstalls—not for a machine full of data you care about.

### 1. Bootstrap Neo on the host

```bash
nix-shell --extra-experimental-features "nix-command flakes" -p git

nix run --extra-experimental-features "nix-command flakes" --refresh \
  github:madebydamo/neo#neo -- init
```

This creates your homeserver configuration (from the official template) and starter settings.

After a full Neo install, configuration usually lives under:

`/var/neo/DATA/AppData/configuration`

### 2. Configure (prefer the web UI when available)

For the **first** bring-up, put at least the [minimal starter config](#minimal-starter-config) in place (domain, email, SSH key, login user, SWAG + Neo UI enabled).

Then apply:

```bash
nix run --extra-experimental-features "nix-command flakes" \
  github:madebydamo/neo#neo -- activate
```

Once the **Neo** service is up, open the web UI in your browser. From then on:

1. Change options in the UI  
2. Use **Activate** in the UI  

You should not need the terminal for everyday service toggles.

### 3. Day-to-day (normal users)

| Do this | Not required |
|---------|----------------|
| Neo web → change settings → Activate | Learning the full CLI |
| Keep auto-update enabled if you want hands-off upgrades | Manual package hunts |

Power users: optional [CLI reference](CLI.md).

---

## Path B — Install from your laptop (nixos-anywhere)

Use this when the target is **not** Neo yet, or you want a clean install from another computer. Can **format the remote disk** automatically ([Disko](#automatic-disk-layout-disko)).

**Shortcut: `neo bootstrap`.** One guided command does steps 1–4 below and waits until the web UI answers:

```bash
nix run --extra-experimental-features "nix-command flakes" \
  github:madebydamo/neo#neo -- bootstrap ./myserver
```

It asks for the server (`root@IP`, any Linux with root SSH or a NixOS installer; or a user with sudo such as `homeserver@` on a machine that already runs Neo, the sudo password is asked once), its name, domain, certificate email, a web login, an optional Linux password, the disk and what the other disks are for (listed from the machine) and automatic snapshots. If the server has no public address, give your streamproxy edge (an existing Neo server, `homeserver@edge`): bootstrap adds the tunnel there, activates it and fills in rathole on the new server. Before installing it can open `neo web` on the new config repo for more settings, and it checks the domain's DNS. Run it again with the same folder to change an answer or retry after a failure; Enter keeps the earlier answers. When the server is up you can delete the folder: the server keeps its own copy of the config repo. Details: [design/bootstrap.md](design/bootstrap.md).

The manual steps:

### Prerequisites

**Your laptop:**

- [Nix installed](https://nixos.org/download/) with [flakes enabled](https://wiki.nixos.org/wiki/Flakes)  
- Must be able to **build `x86_64-linux`** (a typical x86_64 Linux machine). `nix run github:madebydamo/neo#neo` currently only provides that architecture.  
- Network path to the target over SSH  

If you are on a **Mac**, a live USB, or a machine that cannot build `x86_64-linux`, skip this path and use [when the laptop cannot build](#when-the-laptop-cannot-build-mac-live-usb-or-wrong-architecture). Passing `--system x86_64-linux` on Darwin still needs a Linux builder; it will not magically cross-compile NixOS.

**Target machine** ([nixos-anywhere requirements](https://nix-community.github.io/nixos-anywhere/)):

- Reachable via **SSH** as root, or a user with **passwordless sudo**  
- Either a **NixOS installer**, or **x86_64 / aarch64 Linux with [kexec](https://man7.org/linux/man-pages/man8/kexec.8.html)** support (common on VPS images), and roughly **≥ 1.5 GB RAM** free for the installer step  
- You accept that Disko will **erase** the disks you configure  

Official docs require **kexec** (or a NixOS installer)—not KVM—on the target for the remote install path. A live USB’s root is usually a **tmpfs**; there is often not enough space to build on the target unless you [mount extra disk](#when-the-laptop-cannot-build-mac-live-usb-or-wrong-architecture).

### 1. Init Neo on the laptop

```bash
mkdir -p ~/neo-homeserver && cd ~/neo-homeserver

cat > settings.toml << 'EOF'
# neoInput defaults to github:madebydamo/neo on both profiles.
# Put a laptop checkout on local only; the server profile stays on GitHub.
# [neo-cli.local]
# configPath = "./build"
# neoInput = "git+file:/path/to/neo"
# template = "/path/to/neo#homeserver"
# [neo-cli.server]
# configPath = "/var/neo/DATA/AppData/configuration"
# neoInput = "github:madebydamo/neo"

[services.system-updater]
enabled = true
EOF

nix run --extra-experimental-features "nix-command flakes" --refresh \
  github:madebydamo/neo#neo -- --settings ./settings.toml init
```

Configuration appears under `./build` (local profile). The same settings file carries a **server** profile path for the homeserver and neo-bootstrap — no manual path rewrite before install.

### 2. Fill in domain, keys, disks

Before installing, set at least:

1. **Your SSH public key** (or you lock yourself out)  
2. **Disko** enabled and `mainDisk` set to the target disk (`lsblk` over SSH—e.g. `/dev/sda`, `/dev/vda`, `/dev/nvme0n1`)  
3. Domain, email, tinyauth user, services — [minimal starter config](#minimal-starter-config)  

### 3. Edit with Neo web on the laptop (do **not** Activate for the remote)

```bash
nix run --extra-experimental-features "nix-command flakes" \
  github:madebydamo/neo#neo -- --settings ./settings.toml web
```

Use the UI to fill domain, keys, Disko disk path, users, plugins, etc.

**Important:** do **not** press **Activate** here if this config is meant for the **remote** machine. Activate applies to the computer you are sitting on. For Path B, first install is **nixos-anywhere**; Activate is for later, **on the server**.

### 4. Install with nixos-anywhere

```bash
cd build
nix flake show   # confirm nixosConfigurations.neo exists

nix run github:nix-community/nixos-anywhere -- \
  --flake .#neo \
  --generate-hardware-config nixos-generate-config ./hardware-configuration.nix \
  --target-host root@TARGET_IP
```

With Disko enabled in your config, Neo already describes the disk layout—no separate disk file required for the default single-disk ZFS setup.

When it finishes, the target reboots into Neo/NixOS. SSH host keys change; clear old entries if needed:

```bash
ssh-keygen -R TARGET_IP
```

Then [first login](#first-login) as `homeserver@TARGET_IP`. Root SSH is disabled (`PermitRootLogin = no`).

---

## When the laptop cannot build (Mac, live USB, or wrong architecture)

Path B fails when:

- The laptop is **not** `x86_64-linux` (typical error on an Apple Silicon Mac: flake does not provide `apps.aarch64-darwin.neo` / `packages.aarch64-darwin.neo`)
- The laptop and target have **different architectures**, so nixos-anywhere cannot build the system locally
- The target is a **NixOS live USB** (or similar): `/` and `/nix` sit on a tmpfs, so a local `neo` / NixOS build runs out of space

**Workaround:** treat the target as Path A. Boot it (installer USB is fine), give Nix a real disk for the build, run `neo init` **on the machine**, then let Disko format the OS disk. The target still needs to be **x86_64-linux** for `github:madebydamo/neo#neo` (same CLI limitation as Path B).

If the box has **two drives** (example: SSD for Neo, HDD for extra space):

1. In Disko, set `mainDisk` to the **SSD** you are willing to wipe (the OS disk).
2. On the live system, **mount the HDD** somewhere durable and point Nix scratch at it so the build is not stuck in RAM/tmpfs. Device names vary (`lsblk`); do **not** mount the disk Disko will erase.

```bash
# Example only — use the extra disk, not mainDisk
lsblk
mkdir -p /mnt/scratch
mount /dev/sdb1 /mnt/scratch          # extra HDD partition
mkdir -p /mnt/scratch/tmp /mnt/scratch/nix
export TMPDIR=/mnt/scratch/tmp
# Optional: if /nix is still filling the USB tmpfs:
#   mount --bind /mnt/scratch/nix /nix
```

3. Install Nix if needed, then run the [Path A](#path-a--machine-already-runs-nixos) `nix run github:madebydamo/neo#neo -- init` commands **on the target** (not from the Mac).
4. Put [minimal starter config](#minimal-starter-config) in place, including your SSH public key and Disko `mainDisk`.
5. `neo activate` (or the equivalent first switch) on the target. Disko formats the SSD.
6. After Neo is up, you can add the HDD under Disko `additionalDisks` in the web UI **if you accept that Disko will wipe that disk**. Unmount the scratch mount first. If you want to keep the HDD as-is, leave it out of Disko.

`nixos-anywhere --build-on-remote` is the same idea (build on the target) and has the same space requirement: the live image still needs a disk for `/nix` / `TMPDIR`.

---

## First login

After install, SSH as **`homeserver`** with the key in `core.ssh.authorizedKeys`:

```bash
ssh homeserver@TARGET_IP
```

- There is **no default password**.
- Root login over SSH is off.
- `homeserver` is the account `neo` and the web UI run as. SSH there and `neo edit` / `neo web` work without a sudo password.
- `admin` is a separate wheel user (same SSH keys, same `hashedLinuxPassword`) for interactive sudo and remote Nix builds. `neo` as `admin` re-execs with `sudo -u homeserver`, which needs that password.
- Optional: set `core.hashedLinuxPassword` (web UI helper or `mkpasswd -m sha-512`) if you want a console or sudo password. Leave it empty to keep password login locked.

Open the **Neo web UI** in a browser (once DNS and SWAG are happy) and manage the homeserver from there.

Your apps open only after SWAG has its first HTTPS certificate, and that needs working DNS and port 80. While the certificate is missing, `swag-certificate` is a failed unit (`systemctl --failed`) and SWAG asks again on its own: 5 minutes after the first failure, then after 10, 20, 40 and so on, up to every 6 hours. `docker logs swag` shows the reason. To try again at once, restart `docker-swag`; Let's Encrypt allows 5 failed checks per name and hour.

---

## Minimal starter config

Enough for a machine with **public IP**, **DNS** for your domain, and ports **80/443** open.

Generate a tinyauth password hash:

```bash
docker run -i -t --rm ghcr.io/tinyauthapp/tinyauth:v5.2.0 user create --interactive
```

(or use helpers in Neo web after bootstrap)

```toml
[core]
hostname = "homeserver"
# Optional. Empty = no Linux password (SSH keys only). There is no default.
# hashedLinuxPassword = "$6$rounds=...hash-from-mkpasswd..."

[core.ssh]
authorizedKeys = [
  "ssh-ed25519 AAAA... your-key",
]

# [neo-cli]
# local and server neoInput default to github:madebydamo/neo
# local.configPath defaults to ./build; server.configPath defaults to appdata/configuration

[services.system-updater]
enabled = true

[services.swag]
enabled = true
domain = "example.com"
email = "you@example.com"

[services.tinyauth]
enabled = true
# Web UI login (not a Linux account). Linux SSH is homeserver@ + authorizedKeys.
users = [
  "you:$2a$10$REPLACE_WITH_BCRYPT_HASH",
]
# Optional per-user app ACLs (neo service names). Empty = full access.
# [services.tinyauth.access.guest]
# allow = ["searxng", "pastebin"]
# [services.tinyauth.access.kid]
# block = ["webtop"]

[services.neo]
enabled = true

[services.filebrowser]
enabled = true
```

**Path B — add Disko** (destructive format of that disk):

```toml
[disko]
enabled = true
mainDisk = "/dev/sda"
```

### Sign in with OAuth (optional)

Tinyauth can offer one or more OAuth sign-in buttons next to (or instead of) the local `users`. You need at least one user or one enabled provider. Each provider has an ID (lowercase letters and digits). Register this redirect URI at the provider: `https://<tinyauth subdomain>.<domain>/api/oauth/callback/<id>`.

| Type | Use for |
|------|---------|
| `generic` | Any OAuth2 / OIDC server: Authentik on this box, Keycloak, Google, … Set `authUrl`, `tokenUrl`, `userinfoUrl`. |
| `entra` | Microsoft Entra ID. Set `tenantId`; URLs and groups come from Microsoft. |

```toml
[services.tinyauth.oauth.authentik]
type = "generic"
buttonName = "Authentik"
clientId = "..."
clientSecret = "..."
authUrl = "https://authentik.example.com/application/o/authorize/"
tokenUrl = "https://authentik.example.com/application/o/token/"
userinfoUrl = "https://authentik.example.com/application/o/userinfo/"
```

`oauthGroups` lists the groups whose members may use apps at all; `groupAccess` narrows each group to some apps. `oauthAutoRedirect` skips the login page and goes straight to one provider. In the web UI all of this sits in the tinyauth OAuth section.

Authentik itself is an optional service (`[services.authentik]`). It is the login for its own site, so tinyauth does not sit in front of it. Fill `services.authentik.email` (SMTP) if you want password recovery and magic-link mails.

---

## Automatic disk layout (Disko)

For greenfield installs, Neo can partition with [Disko](https://github.com/nix-community/disko):

| Setting | Meaning |
|---------|---------|
| `enabled` | Turn on automatic layout |
| `mainDisk` | Disk to wipe for the OS (boot partitions + ZFS or ext4) |
| `filesystem` | `zfs` (default: snapshots, ZFS backups) or `ext4` (one plain filesystem, lighter on slow or small machines; no snapshots) |
| `poolName` | ZFS pool name (default `zroot`) |
| `additionalDisks` | Extra disks → mount points (e.g. media); same format as `filesystem` |
| `autoSnapshot` | Automatic snapshots of Neo data and how many to keep (default: 4 × 15-minute, 12 hourly, 7 daily, 4 weekly, 3 monthly) |

Default: boot partition + ZFS for the system and Neo data (with snapshots on Neo’s data dataset). Snapshots you take by hand in the web UI are never pruned, and pinned ones are kept. One disk today: `mainDisk` becomes the OS pool (`zroot`). Extra disks in `additionalDisks` each get their own pool.

With `filesystem = "ext4"`, `mainDisk` gets the same boot partitions and one ext4 filesystem for `/`; Neo's data is a plain folder on it. There are no snapshots, `format = "zfs"` backups are refused, and `files` / `encrypted` backups copy the live folder. Extra disks get one ext4 filesystem each (mounted with `nofail`). The format only applies when the disk is partitioned: to change it on a running machine, reinstall it with `neo restore --disko ext4` (or `zfs`).

Use the disk's `/dev/disk/by-id/…` name for `mainDisk`; `/dev/sda` and `/dev/nvme0n1` can change between boots.

**Booting.** The layout is a 1 MB BIOS boot partition, a 1 GB EFI system partition at `/boot`, and the ZFS pool (or the ext4 root). GRUB is installed for both UEFI (in the fallback path `\EFI\BOOT\BOOTX64.EFI`) and legacy BIOS (MBR + the BIOS boot partition), so the same disk boots on cloud VMs with SeaBIOS and on UEFI bare metal. On UEFI, every boot loader install also makes sure the firmware has a **NixOS** boot entry: if it is missing, it is created first in the boot order, and entries of Neo installs whose partition is gone are removed. An entry that exists keeps its place, so you can still put network boot first on purpose. A `startup.nsh` on the ESP boots the disk from the EFI Shell, for firmware that ends up there. Turn the entry off with **Disko → Advanced → Add a firmware boot entry** (`bootEntry = false`).

This matters on rented servers: some hosters boot PXE first, then the previous OS's entries, then the EFI Shell. Disko replaces the ESP, the old entries point nowhere, and without a NixOS entry the machine stops in the EFI Shell after a successful install. Disks partitioned by an older Neo (no BIOS boot partition) keep booting via UEFI; they get the BIOS boot only with a reinstall.

`just test-disko-boot` (in the Neo repo) installs this layout into disk images and boots them from the disk under UEFI and BIOS firmware.

Snapshots are restorable from the web UI (only Neo's data dataset is snapshotted, never the system or `/nix`):

- **Service pane → Snapshots:** list, *Snapshot now*, *Restore*. Restore takes a `neo-prerestore-<service>-…` snapshot, stops `neo-<service>.target`, copies the service's appdata folder back from the snapshot (other services are untouched), and starts it again.
- **Versioning → Data snapshots:** restores *all* Neo data (every service's appdata and the config repo). The server reboots and the initrd swaps `zroot/neo` for a clone of the snapshot; the replaced state stays as `zroot/neo.prev-<ts>` and is listed there, so a restore can be undone. This restores files only. Run *Activate* afterwards, or use *+ boot gen N* to also boot the system generation that was active when the snapshot was taken.

**Only enable when you intend to erase those disks.**

Live USB with too little space: [mount a second disk for the build](#when-the-laptop-cannot-build-mac-live-usb-or-wrong-architecture), keep `mainDisk` on the drive you want Disko to format.

---

## No public IP? Streamproxy

If the homeserver cannot accept inbound 80/443:

| Role | Where | Job |
|------|--------|-----|
| **Public edge** | VPS / box with public IP | **streamproxy** (+ optional local apps) |
| **Homeserver** | Home / private network | Your **data and apps**; tunnels out |

You still need:

1. **DNS** for your domains → **public** machine’s IP  
2. A working tunnel (rathole client on the homeserver, matching token on streamproxy)  
3. HTTPS and auth still terminate in the Neo stack as described in [ARCHITECTURE.md](ARCHITECTURE.md)  

Illustrative fragments (tokens must match; check current ports in the UI):

**Public edge:**

```toml
[services.streamproxy]
enabled = true

[services.streamproxy.entries.home]
url = "home.example.com"
token = "shared-secret-token"
wildcard = true
includeTopLevel = true
```

**Homeserver (data stays here):**

```toml
[services.swag]
enabled = true
domain = "home.example.com"
email = "you@example.com"

[services.rathole]
enabled = true

[services.rathole.servers.primary]
remoteAddr = "edge.example.com"
name = "home"
token = "shared-secret-token"
```

A tunnel's domain can sit below the edge's own domain (edge `example.com`, tunnel `home.example.com` with `wildcard = true`): the tunnel gets `home.example.com` and every name below it, the edge keeps the rest. The more specific name always wins.

`port` defaults to 2223, the streamproxy tunnel port. Change it only if your edge uses another port. `name` is the streamproxy entry name (`home` above).

The older form with `remoteAddr`, `name` and `token` directly in `[services.rathole]` still works. `neo migrate` (part of `neo update`) moves it to `servers.primary`, with the token in `secrets.yaml` or `secrets.sops.yaml`. The unit is then `rathole-primary` instead of `rathole`.

#### Two edges (failover)

Add one entry for each edge. Every enabled entry gets its own tunnel and its own unit (`rathole-<name>`), and all of them run at the same time.

```toml
[services.rathole.servers.edge1]
remoteAddr = "edge1.example.com"
name = "home"
token = "token-of-edge1"

[services.rathole.servers.edge2]
remoteAddr = "edge2.example.com"
name = "home"
token = "token-of-edge2"
```

1. On each edge, add the streamproxy entry (`entries.home`) with the same domain and the token of that edge.
2. In DNS, give the domain and `*.domain` one A record (and AAAA, if the edge has IPv6) for each edge.

For `remoteAddr`, use the IPv4 address of the edge or a name that has no AAAA record. Rathole tries only the first address of a name, and streamproxy accepts tunnels on IPv4 only.

If one edge is down, the other tunnel is not affected. Clients choose one of the addresses and try the next one when it does not answer. DNS itself does no health check, so some clients wait for a timeout first. A certificate check by Let's Encrypt can also reach the edge that is down; SWAG tries the renewal again later.

One public IP and one homeserver? Run SWAG on that IP and leave streamproxy off.

### Per-service ingress

Each reverse-proxied service has an **`ingress`** multi-select: **`local`** (LAN), **`tailscale`** (tailnet), **`netbird`** (the NetBird network, by `services.netbird.networkRange`), **`web`** (any public visitor address, including through rathole/streamproxy, IPv6 included). Pick any combination; the default is all four. A list written before NetBird existed does not contain `netbird`: the build warns which apps are closed to NetBird. Dropping **`web`** makes that vhost return the neo **404** page to public addresses; HTTP-01 on port 80 still works so certificates renew. Behind rathole, `services.rathole.isWeb = true` forces every request arriving through the tunnel to count as **`web`** regardless of the address the tunnel server saw. Example — pastebin LAN-only:

```toml
[services.pastebin]
enabled = true
ingress = ["local"]
```

## Secrets and encryption

Passwords, tokens and API keys (settings marked as secret, shown masked in the web UI) can live in three places. Pick one under **Settings → Secrets**:

| Where | What it means |
|-------|---------------|
| **In settings.toml** (default) | As before: everything in one file. Keep the config repo private. |
| **secrets.yaml** (*Move to secrets.yaml*) | Secrets in their own file next to `settings.toml`, still plain text. |
| **Encrypted** (*Encrypt*) | Secrets in `secrets.sops.yaml`, encrypted with [sops](https://github.com/getsops/sops). Safe to keep in a repo on GitHub. |

Editing doesn't change: the web UI shows and saves secrets the same way in all three modes. **Activate** after switching.

**Who can decrypt.** The machine itself (its SSH host key, `/etc/ssh/ssh_host_ed25519_key`) and every `ssh-ed25519` key in **System → SSH** (`core.ssh.authorizedKeys`). If you can log in with an ed25519 key, you can decrypt. RSA and other key types can still log in but can't decrypt. Encrypting refuses to start without at least one ed25519 key. Keys of other computers (a server that builds updates here) go into **Machine SSH keys** (`core.ssh.machineKeys`): they log in as `homeserver` but never decrypt.

**Escrow.** When you encrypt on the machine, Neo also writes `identity.sops.yaml`: the machine's SSH host key, encrypted to your SSH keys only (not to the machine). With it, a reinstalled machine gets its old identity back and can decrypt its secrets again ([rebuild from the config repo](#rebuild-a-machine-from-its-config-repo)).

**Adding or removing SSH keys.** A save in the web UI re-encrypts right away. After editing `authorizedKeys` by hand, run `neo secrets rekey`. A removed key can still read old versions in the git history: change the secrets themselves if a key is compromised.

**Terminal.** `neo secrets split | enable | disable | rekey` do the same as the buttons ([CLI](CLI.md)). On a checkout with your own key, `sops edit secrets.sops.yaml` works too (`.sops.yaml` is generated). sops reads your key from `~/.ssh/id_ed25519`, or from `SOPS_AGE_SSH_PRIVATE_KEY_FILE`.

What stays out of git anyway: decrypted values only exist in `/run/neo-secrets` (RAM) on the running machine, readable by root and the service that needs them.

## Backups

The **backup** service copies all Neo data (`/var/neo`: every service's appdata and the config repo) every night, to every **destination** you list. Several destinations make a 3-2-1 backup: e.g. a USB disk on the server and a friend's computer. A destination that fails is skipped and reported, the others still get their copy. Settings in the web UI under **Backup**, or in `settings.toml`. Per destination (`[services.backup.destinations.<name>]`):

| Setting | Values |
|---------|--------|
| **Back up to** (`target`) | `ssh`: another computer you can log in to · `disk`: a disk attached to this server · `store`: a [Neo backup store](#backup-store), only needs HTTPS |
| **Backup format** (`format`) | `files`: a plain copy with rsync, any filesystem · `encrypted`: encrypted on this server before it leaves (restic), keeps versions, any computer with SFTP or any disk · `zfs`: ZFS snapshots with `zfs send`, faster and keeps versions, needs ZFS on both sides and the Disko layout here |
| `host`, `user`, `extraOptions` | the SSH login (`ssh` only), e.g. `extraOptions = ["-p", "23"]` |
| **Backup folder** (`remotePath`) | `files`/`encrypted`: a folder; on another computer relative to the user's home, on a disk the absolute path below its mount point |
| **Backup dataset** (`dataset`) | `zfs`: e.g. `tank/backup/myhome`, created on the first run |
| **Keep hourly/daily/weekly/monthly/yearly backups** (`keepHourly` … `keepYearly`) | `zfs`/`encrypted`: the newest backup of each hour, day, week, month or year is kept for that many of them (default 12 hours, 7 days, 4 weeks, 3 months, 0 years, like the automatic snapshots). The newest backup always stays |
| **Restore order** (`priority`) | `neo restore` tries lower numbers first and takes the next one if a destination can't be read (default 100, then by name) |
| `enabled` | `false` pauses a destination; its backups stay |

```toml
[services.backup]
enabled = true
schedule = "03:00:00"

[services.backup.destinations.usb]
target = "disk"
remotePath = "/mnt/usb/neo"
priority = 10                  # fastest to restore from

[services.backup.destinations.friend]
host = "backup.example.com"
user = "root"
format = "zfs"
dataset = "tank/backup/myhome"

# The same computer twice: one folder on each of its disks.
[services.backup.destinations.friend-disk2]
host = "backup.example.com"
user = "root"
format = "encrypted"
remotePath = "/mnt/disk2/myhome"
```

- On the Disko (ZFS) layout every run copies **from a snapshot**, so databases are copied at one moment.
- The login key is the server's **SSH host key** by default. Put its public key (**System → SSH**) into the backup computer's `~/.ssh/authorized_keys`. The host key is part of the encrypted config repo, so a restored machine and `neo restore` log in with the same key. (Backups set up before this kept the `homeserver` user's key; that key is not restored with the machine.)
- `zfs` to a non-root user: on the destination, `zfs allow <user> create,receive,mount,destroy,hold <parent dataset>`. The first run sends everything, later runs only the changes. It never overwrites a dataset that holds something else.
- `disk`: the disk must be mounted (`files`) or its pool importable (`zfs`). A `files` backup refuses to write onto the system disk, so an unplugged disk doesn't fill `/`.
- Run one now: `sudo systemctl start backup` (all destinations), log: `journalctl -u backup`, per destination `/var/log/backup-<name>.log`.
- Settings from before destinations existed (the keys directly under `[services.backup]`) become the destination `main` with `neo update`.

### Backup store

The **backup-store** service lets another server keep its backups on this one, reachable only over HTTPS (SSH inside a WebSocket, through SWAG). All three formats work, and `neo restore` reads from it too.

On the store, list each server. The key is that server's own (**System → SSH** there). For an **encrypted** backup that is all: the keys in System → SSH on that server, the ones that can open its backup, may also read it from the store after its next backup run. For the other formats, add your own key as well if you want to restore without the server:

```toml
[services.backup-store]
enabled = true
storage = "dataset"            # or "folder" (no ZFS snapshot backups)
dataset = "tank/backup-store"  # default: on the main pool, with a build warning
path = "/mnt/backups"          # must be outside the data volume
encrypted = true               # dataset only, new datasets only
encryptionKey = "…"            # keep a copy elsewhere

[services.backup-store.clients.myhome]
format = "encrypted"
publicKeys = ["ssh-ed25519 AAAA…"]
```

On the other server, a destination:

```toml
[services.backup.destinations.store]
target = "store"
storeUrl = "https://backup.example.com"
storeClient = "myhome"         # default: its hostname
format = "encrypted"
# format = "zfs": dataset = "tank/backup-store/myhome/neo"
```

- Each server has its own private space and can only run backup commands. **Encrypted** is the format to use when you don't trust the store's owner: **Encrypt the stored backups** only protects against a stolen disk.
- Plain files show the store's account as owner; the real owners are kept in extended attributes and come back with a restore.
- The stored backups are not in this server's own backup. A dataset on its main disk is erased when this server is restored.

### Encrypted backups

With **Backup format** `encrypted` the backup computer or disk only stores encrypted data. The key sits next to the backup as `neo-backup.age`, readable only with this server's host key or one of the ed25519 keys in **System → SSH**, the same keys that open your encrypted secrets. Nothing to write down, and nothing extra to keep safe.

- If the server dies **and** you lost its config repo, your SSH key alone gets everything back. The config repo is inside the backup:

  ```bash
  neo restore --from-backup user@backup.example.com:myhome --host root@NEW --key ~/.ssh/id_ed25519
  # or only take the repo out:  neo backup extract-config user@backup.example.com:myhome
  # from a backup store:         --from-backup https://myhome@backup.example.com/myhome
  ```

  For this you must be able to log in to the backup computer yourself: add your own public key there too, not only the server's.
- Key changes in **System → SSH** apply at the next backup. After removing someone's key, or if the server's key may have leaked, run `neo backup rotate-key` on the server. It makes a new key and a new full backup, then deletes the old one (the old one stays usable until then).
- `neo-backup.age` is safe even if others can read it: without one of those private keys it can't be opened or guessed.

---

## Rebuild a machine from its config repo

If the machine dies or moves, `neo restore` rebuilds it from two things: the config repo (with encrypted secrets) and the backup the repo configures. Details and the manual steps behind it: [RESTORE.md](RESTORE.md).

You need:

- the config repo on a git host, committed. Neo doesn't push it yet; as `homeserver` on the machine:

  ```bash
  cd /var/neo/DATA/AppData/configuration     # neo-cli.server.configPath
  git remote add origin git@github.com:you/homeserver-config.git
  git push -u origin HEAD
  ```

  Encrypt first ([above](#secrets-and-encryption)) if the repo isn't private.
- one of the ed25519 private keys listed in **System → SSH** at the time of the last push.
- root SSH to the new machine: any Linux (a hoster's fresh Ubuntu is fine) or a booted NixOS installer.

From your laptop (needs Nix):

```bash
nix run --extra-experimental-features "nix-command flakes" \
  github:madebydamo/neo#neo -- restore git@github.com:you/homeserver-config.git \
  --host root@203.0.113.7 --disk /dev/disk/by-id/nvme-… --key ~/.ssh/id_ed25519 --reboot
```

Or on the new machine itself, booted from a NixOS installer, as root: the same without `--host`.

What happens, with a plan shown and a "yes" asked before the disk is erased:

1. Not an installer yet? nixos-anywhere boots one into the machine's RAM (kexec).
2. The repo is cloned and adapted to the machine: `--disk` sets `disko.mainDisk`, and a new `hardware-configuration.nix` is generated (`--keep-hardware` keeps the repo's). This is one commit, "restore: …".
3. The escrowed host key is decrypted with your key (`identity.sops.yaml`), so the machine keeps its identity and decrypts its secrets on first boot; `core.git.tokens` go to Nix for private plugins.
4. Disko partitions the disk, the data comes back from the backup (the newest ZFS snapshot, or the files), and `nixos-install` installs. The backup's copy of the config repo is kept next to it as `configuration.from-backup`; the repo from git is the one installed.
5. `--reboot` boots the restored system.

Useful flags: `--check` (plan only, changes nothing), `--data none` (no data), `--data-from /mnt/usb/myhome` (a files or encrypted backup on a disk you mounted on the new machine), `--from-backup user@host:folder` (restore from that backup; without the repo argument the config repo comes out of it too, see [Encrypted backups](#encrypted-backups)), `--host root@IP:PORT`. Over `--host` the restore runs on the machine as the unit `neo-restore`: it keeps going if your laptop disconnects (`ssh root@IP journalctl -fu neo-restore`).

Before you wipe a running machine, read the [checklist](RESTORE.md#before-you-start-check-these-facts): DNS, private plugins, the provider's boot order.

For a private repo, use an SSH URL with your key loaded (`ssh-agent`). Don't put a token in the URL: it would end up as the restored repo's remote.

Without `identity.sops.yaml` (plain secrets, or a repo that was never encrypted on the machine), the restore still works, but the machine gets a new host key. Re-trust it on your clients, and update forges and the backup computer if they trusted the old one. An encrypted repo without an escrow can't be restored this way: decrypt (`neo secrets disable`) and re-encrypt on a running machine first.

---

## After install

1. SSH as `homeserver@…` if you need a shell ([first login](#first-login))  
2. Open **Neo web**  
3. Enable services, set users, add [plugins](PLUGINS.md) under **Settings → System → Plugins**  
4. **Activate** from the UI. The changes preview shows what will change first, including updated flake inputs and plugins  
5. Leave **system-updater** (and **docker-updater**) on if you want hands-off upgrades  
6. Optional: [encrypt secrets](#secrets-and-encryption) and push the config repo, so the machine can be [rebuilt from it](#rebuild-a-machine-from-its-config-repo)
7. Optional: set up [backups](#backups) (local ZFS snapshots, and the **backup** service to another computer or disk), the **Geo & IP filter** of the default access (`/configuration/core/access`; each app can change it in its Access section), and the SWAG **Auto ban** and **CrowdSec** sections if the machine is on the public web  

Restart and shut down live under **Settings → Power**. Booting an older generation lives under **Versioning**.

Optional terminal tools: [CLI.md](CLI.md).

---

## Learning links

| Topic | Link |
|-------|------|
| Install Nix | https://nixos.org/download/ |
| Flakes (if Path B) | https://wiki.nixos.org/wiki/Flakes |
| nixos-anywhere | https://nix-community.github.io/nixos-anywhere/ |
| Disko | https://github.com/nix-community/disko |
| Ownership / self-managed life (inspiration) | [Louis Rossmann · decline of ownership](https://www.youtube.com/watch?v=rk3snANxYMY) · [FUTO self-managed guide](https://wiki.futo.org/wiki/Introduction_to_a_Self_Managed_Life:_a_13_hour_%26_28_minute_presentation_by_FUTO_software) |
| How Neo protects traffic | [ARCHITECTURE.md](ARCHITECTURE.md) |

Questions and issues: [github.com/madebydamo/neo](https://github.com/madebydamo/neo).
