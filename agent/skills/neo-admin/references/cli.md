# `neo` CLI reference

Checked against `neo --help` of the current source (each subcommand's `--help`). A server on an older Neo can have fewer commands or flags: `ssh homeserver@HOST 'neo <command> --help'` is the truth for that server.

Every command takes `-h` (short help) and `--help` (long help, with the environment variables).

## Where a command runs

| Where | Commands |
|-------|----------|
| On the server, as `homeserver` | `activate`, `update`, `update-inputs`, `migrate`, `build`, `generation …`, `settings …`, `docker-update`, `secrets …`, `backup rotate-key`, `security …`, `web` (already runs as `neo-web`) |
| On your computer | `bootstrap`, `restore --host`, `restore --vm`, `vm …`, `backup extract-config`, `backup list --from-store`, and `init` / `build` / `web` for a local config (`--profile local`, default `./build`) |
| On a NixOS installer, as root | `restore` without `--host` |
| Interactive, needs a terminal | `edit` (vim), `git` / `lg` (lazygit), `bootstrap` without `--defaults` |

Without Neo installed: `nix run github:madebydamo/neo#neo -- <command>` (x86_64-linux only).

## Global flags

They work before or after the subcommand (`neo --dry-run activate` = `neo activate --dry-run`).

| Flag | Env | Meaning |
|------|-----|---------|
| `--dry-run` | | Print the actions; change nothing |
| `--settings <FILE>` | | Settings file to load. Default: `/etc/neo/settings.toml` when it exists, else `./settings.toml`, else built-in defaults. It also defines `configPath` per profile under `[neo-cli]` |
| `--profile local\|server` | `NEO_PROFILE` | Default: `server` when `/etc/neo/settings.toml` exists, else `local` |
| `--section local\|server` | `NEO_SECTION` | Alias for `--profile` |
| `--config-path <DIR>` | `NEO_CONFIG_PATH` | Work on this config repo instead of the profile's `configPath` (newer Neo only) |
| `--neo-input <REF>` | `NEO_NEO_INPUT` | Override the profile's `neoInput` |
| `--template <REF>` | `NEO_TEMPLATE` | Override the profile's `template` |
| `--remote-url <URL>` | `NEO_REMOTE_URL` | Override `repoUrl` |
| `--nix-path <PATH>` | `NIX_BINARY_PATH` | nix binary |
| `--sudo-path <PATH>` | `SUDO_BINARY_PATH` | sudo binary |
| `--lock-wait <SECONDS>` | `NEO_LOCK_WAIT` | Wait for a conflicting operation instead of failing at once (default 0) |

Profiles: `[neo-cli.server]` (`configPath`, default `/var/neo/DATA/AppData/configuration`; `neoInput`; `template`) and `[neo-cli.local]` (`configPath` default `./build`). Shared keys stay under `[neo-cli]` (`repoUrl`, `defaultBranch`). On a server, `neo` started as another user re-runs itself as `homeserver` with `sudo -u homeserver`.

## Locks

These take the **system lock**, so only one runs at a time and never during a web UI restore, Clear appdata, Nix store repair or restart: `activate`, `update`, `update-inputs`, `generation switch|boot`, `init`, `build`, `migrate`, `paste-settings`, `generate-hardware`, `nuke`, `secrets …`. `settings patch` takes it shared (like a web UI save). `docker-update <c>` locks only that container's unit. No lock: `web`, `edit`, `git`, `lg`, `generation list`, `restore`, `bootstrap`, `backup …`, `settings get`.

A conflict fails at once: `Error: Blocked: Activation in progress (started 12:03)`. `--lock-wait 600` waits instead. Locks are `flock`s in `/run/neo/locks` and end with the process, also after a crash.

## Apply and update

### `neo activate [--mode switch|boot] [--activation-suffix S] [--skip-cert-check]`

Build this machine's config once and apply the built closure directly: `write-flake`, build the system toplevel, pre-stage SWAG certificates when domains or the certificate provider changed, commit the config repo on the branch `activation_<S>`, then `nix-env -p /nix/var/nix/profiles/system --set <toplevel>` and `systemd-run --unit=nixos-rebuild-switch-to-configuration --wait <toplevel>/bin/switch-to-configuration <mode>`. Because it does not invoke `nixos-rebuild --flake`, the flake is evaluated only once and a newer release's Nix is never re-executed against the live store.

- `--mode switch` (default) switches live. `--mode boot` only sets the boot default; the new system runs after the next restart. Env `NEO_ACTIVATION_MODE`.
- A system of another NixOS release (e.g. 26.05 → 26.11) is never switched live: `neo activate` and `neo generation switch` set it as the boot default and say so. `neo-restart-required` then names `system` and `release`.
- Certificate pre-flight: when SWAG is enabled and domains, `onlySubdomains` or `certProvider` changed (or the live certificate is missing/expired), `neo activate` starts a temporary `swag-staging` container without copying live certs (so the live cert is never revoked), forwards only port 80 `/.well-known/acme-challenge/` from live SWAG to `swag-staging:80` while HTTPS stays up, promotes the new cert on success, and aborts before committing or switching on DNS/firewall/rate-limit failure. Pass `--skip-cert-check` (`NEO_SKIP_CERT_CHECK=true`) to bypass it.
- `--activation-suffix S` names the operation: log and state in `/tmp/neo-activations/activation_<S>.{log,json}`, branch `activation_<S>`. Default: the current time. Env `NEO_ACTIVATION_SUFFIX`.
- Exit code 4 of `switch-to-configuration` (success with warnings) counts as success. On another failure the branch stays for inspection.
- It prints the reasons when the new system needs a restart (`neo-restart-required`). It never restarts the server itself.
- `neo --dry-run activate` prints the plan only.

### `neo update [--input NAME]... [--activate] [--update-suffix S]`

Refresh the template files in the config repo, regenerate `flake.nix`, run `nix flake update`, then `neo migrate` from the new Neo. By default it updates all inputs and does not apply (run `neo activate` next). Pass `--input NAME` (repeatable) to update only specific inputs (skips the template refresh unless `neo` is included); pass `--activate` to build and switch in the same run. Log `/tmp/neo-activations/update_<S>.log`.

Template files: a file you did not change is replaced (or removed); a file you changed is merged three-way; on a conflict your version stays and the template's lands next to it as `<file>.neo-new`. Other files (your own `modules/*.nix`) are left alone.

### `neo update-inputs`

Regenerate `flake.nix` from the settings (plugins, inputs) without updating `flake.lock`. `activate` and `update` do this step themselves, so you rarely need it alone.

### `neo build`

Build the system and the test VM without switching, then commit the config repo (`Build: <time>`). For a local config; on a server use `neo --dry-run activate` to look and `activate` to apply.

### `neo migrate`

Apply settings migrations from older layouts to `configPath/settings.toml`. `neo update` runs it for you.

## Generations

| Command | Does |
|---------|------|
| `neo generation list` | Lists the system generations, newest first; `(current)` marks the running one |
| `neo generation switch N` | Switches the running system to generation N now |
| `neo generation boot N` | Makes generation N the boot default (runs after the next restart) |

Data and the config repo are not touched. The next activation or nightly update builds the repo's settings again. The web UI does the same under **Versioning**.

## Settings

### `neo settings get <PATH>`

Print one value of `configPath/settings.toml` as JSON; `null` when unset. `PATH` is dotted: `services.swag.domain`, `core.hostname`, `services.immich` (a whole table), `neo-cli`. Values kept in a secrets file are not shown; a secret still inline in `settings.toml` is.

### `neo settings patch` (JSON on stdin)

Apply changes like a web UI save. Secret values go to the secrets file when the config keeps one.

```bash
echo '[
  {"set":   {"path": ["services","searxng","enabled"], "value": true}},
  {"unset": {"path": ["services","pihole","localIP"], "secret": false}}
]' | neo settings patch          # prints: Saved 2 change(s) to …/settings.toml
```

- `set`: `path` (list of keys) and `value` (any JSON that TOML can hold).
- `unset`: `path` and `secret` (required; `true` when the setting is a secret). The key goes back to its default.
- `neo --dry-run settings patch` prints `DRY-RUN: set …` lines and writes nothing.
- The change waits for `neo activate`.

### Other settings commands

| Command | Does | On a server |
|---------|------|-------------|
| `neo edit` | Opens `configPath/settings.toml` in vim | Needs a terminal; prefer `settings patch` |
| `neo paste-settings` | Copies the loaded settings file (`--settings`, on a server `/etc/neo/settings.toml`) over `configPath/settings.toml` | **Do not.** It drops saved changes that are not activated yet |
| `neo git`, `neo lg` | lazygit in the config repo | Needs a terminal. Do not commit by hand |

## Containers

### `neo docker-update <CONTAINER>`

Pull the container's current image reference again and restart `docker-<CONTAINER>`. A `docker-` prefix in the name is dropped. Locks only that unit. For a newer version under a pinned tag, change the setting instead; for all containers, `sudo systemctl start neo-docker-updater`.

## Secrets

Run on the server. Each takes the system lock and rewrites files in the config repo: ask first.

| Command | Does |
|---------|------|
| `neo secrets split` | Moves secret settings from `settings.toml` into `secrets.yaml` (plain text) |
| `neo secrets enable` | Encrypts them into `secrets.sops.yaml` for this machine's SSH host key and the ssh-ed25519 `core.ssh.authorizedKeys`, and escrows the host key in `identity.sops.yaml` |
| `neo secrets disable` | Decrypts back into a plain `secrets.yaml` |
| `neo secrets rekey` | Re-encrypts for the current host key and authorized keys (after you edit `authorizedKeys`) |

## Backup, restore, new servers

### `neo backup rotate-key`

Encrypted backup, on the server: every encrypted destination gets a new key and a new full backup, then the old repository is deleted. Runs in the background as `backup-rotate-key.service`. Use it after you remove an admin key.

### `neo backup list --from-store <LOGIN>… [--key KEY]`

What a backup store holds, read over your normal SSH login to the store's server (`user@host`, `ssh://user@host:port` or an ssh_config alias): per server the format, versions, size, last backup, and which of your keys (`--key`, `~/.ssh/*.pub`, your agent) can restore it. Changes nothing. On the store's server the same comes from `neo backup-store list [--json]` (any user).

### `neo backup extract-config <BACKUP> [--out DIR] [--key KEY] [--backup-key KEY]`

Copy the config repo out of a backup (encrypted or plain files), e.g. when the server and its repo are gone. `BACKUP`: `user@host:folder`, `ssh://user@host:port/folder`, `https://name@store/folder` (backup store), `ssh+store://name@<login>/folder` (a backup store over SSH) or a local folder. Instead of `BACKUP`: `--from-store <LOGIN> [--client NAME]`. `--out` default `neo-config`. `--key`: admin ssh-ed25519 private key that opens the encrypted backup (default `~/.ssh/id_ed25519`). `--backup-key`: another key for the SSH login to the backup. A key with a passphrase must be in your SSH agent (`ssh-add`): every SSH login to the backup (restic and sftp too) runs with `BatchMode=yes` and fails with `Permission denied (publickey)` otherwise. The `--from-store` login uses `--key` as well as your ssh_config and agent.

### `neo restore [REPO] [options]`

Rebuild a machine from its config repo and its backup. **It erases the target disk.** Run it on a NixOS installer as root, or from your computer with `--host`. Runbook: `docs/RESTORE.md`.

| Option | Meaning |
|--------|---------|
| `REPO` | Git URL, a checkout (its last commit), a bare repo, or a plain copy without `.git`. Leave it out with `--from-backup` to take the repo from the backup |
| `--host root@IP[:PORT]` | Restore that machine from here; nixos-anywhere boots it into an installer first when it runs another system |
| `--from-backup <BACKUP>` | Use this backup instead of the configured one (same forms as `extract-config`). Encrypted: opens with `--key` |
| `--from-store <LOGIN>` | A backup store over your SSH login to its server, for when its web address is down. Without `REPO`: lists its servers, picks one and takes the repo from its backup. With `REPO`: its store destinations are read over SSH first. Repeatable |
| `--client <NAME>` | With `--from-store`: the server to restore (default: the only one your keys open, else it asks) |
| `--store-via auto\|direct\|relay` | With `--host` and `--from-store`: the new machine logs in to the store server itself with your agent (`direct`), or the data goes through your computer (`relay`; keep the terminal open until the data is copied). `auto` (default): direct, then relay |
| `--disk <DISK>` | Disk to install onto (sets `disko.mainDisk`), e.g. `/dev/disk/by-id/…` |
| `--additional-disk MOUNT=DISK` | Put the additional disk at that mount point onto this disk (`MOUNT=none` leaves it out, its files stay on the main disk). Repeat per disk. Without these, restore reads the target's disks and asks for each configured disk that is not there; with `--yes` a missing disk is an error that lists the target's disks |
| `--disko zfs\|ext4` | Turn on Neo's disk layout with this format in the restored config (`disko.enabled`, `disko.filesystem`): moves a machine partitioned by hand onto it |
| `--key <KEY>` | Admin ssh-ed25519 private key (default `~/.ssh/id_ed25519`). With a passphrase: `ssh-add` it first (backup logins run in batch mode) |
| `--backup-key <KEY>` | Another key that may log in to the backup |
| `--data backup\|none` | Data from the configured backup (default) or none (empty install) |
| `--data-from <DIR>` | Read a plain-files backup from this folder on the target (a mounted disk) |
| `--keep-hardware` | Keep the repo's `hardware-configuration.nix` |
| `--check` | Only check and print the plan |
| `--yes` | Do not ask before erasing the disk |
| `--reboot` | Reboot into the restored system when done |
| `--target <DIR>` | Root of the target system (default `/mnt`) |
| `--config <NAME>` | `nixosConfigurations` entry (default `neo`) |
| `--no-install` | Only clone the repo and restore the host key |
| `--build-on target\|client` | With `--host`: where the system is built (default `target`). `client` builds it on this computer (needs Nix, x86_64-linux) and copies it into the target's disk after Disko; for a target with little RAM. `--vm` always builds on the client |
| `--neo <REF>` | Neo flake ref to run on the target (with `--host`) |
| `--vm [NAME]` | Restore into a new VM instead (default name: the config's `core.hostname`). Needs `--on`. Not with `--host`, `--disk`, `--additional-disk`, `--keep-hardware`, `--no-install`, `--data-from` |
| `--on <HOST>` | With `--vm`: the VM host, `user@host[:port]`, an ssh_config alias or `local` (Linux with `/dev/kvm` and Nix) |
| `--original <LOGIN>` | With `--vm`: where the original answers over SSH. The restore refuses while it answers with its recorded host key, and without this address |
| `--force` | With `--vm`: go on although the original answers or cannot be checked, or the host's disk is short |
| `--memory <SIZE>` / `--cores <N>` | With `--vm`: guest RAM (default `8G`, at most the host's free memory minus 2 GiB) and vCPUs (default 4) |
| `--disk-size <SIZE>` | With `--vm`: virtual disk size (default twice the backup, at least `128G`; `256G` when unknown) |
| `--ssh-port <PORT>` | With `--vm`: port on the host's 127.0.0.1 for the VM's SSH (default the first free one from 22220) |
| `--forward <HOST:GUEST>` | With `--vm`: another loopback forward on the host, e.g. `8443:443`. Repeatable |
| `--backup-dir <PATH>` | With `--vm`: a `files` or `encrypted` backup folder on the VM host, shared read-only into the VM (not `zfs`). The data comes from it only, not from the settings' destinations. Without `REPO` the repo comes from it |
| `--keep-on-failure` | With `--vm`: keep the disk image and the key file after a failed restore (`neo vm rm` removes them) |

Always run `--check` first.

With `--vm` this computer builds the system (it needs Nix) and copies it into the VM, so the installer needs no build memory. The plan shows the backup's size from `--backup-dir`, the store, or the first SSH destination that answers. The VM's settings get one commit on the local branch `vm/<name>` (`core.vmCopy`, the VM's disk, `services.pihole.localIP = 10.0.2.15`), and the restored repo refuses pushes. A VM copy holds every backup run (timer, Back up now, rotate-key) until `core.vmCopy.backups = true`; set it only when the original is gone for good (`git push` fails with "This config is a VM copy of …"). Runbook: `docs/RESTORE.md` ("Restore into a VM").

### `neo bootstrap <DIR> [options]`

Install Neo on a new server from your computer. A wizard asks for the server (`root@IP`), name, domain, logins, disk and whether the internet reaches it directly. If not, it adds a tunnel on a streamproxy edge (an existing Neo server, `homeserver@…`) and activates it there. It writes the config repo into `DIR`, then installs with `neo restore --data none` and waits for the web UI. Run it again with the same `DIR` to change answers or retry. Design: `docs/design/bootstrap.md`.

Flags (each answers one question): `--host root@IP[:PORT]`, `--key` (its `.pub` becomes an admin key), `--hostname`, `--domain`, `--email` (certificates), `--disk` (erased), `--public true|false`, `--edge [homeserver@]HOST[:PORT]`, `--server-neo-input` (e.g. `github:madebydamo/neo/dev`), `--web` (open `neo web` on the repo before the install), `--defaults` (ask nothing; fails when an answer is missing; the web login password can only be typed), `--no-install` (repo and edge only), `--neo` (Neo ref on the installer).

### `neo init`, `neo generate-hardware`, `neo nuke`

| Command | Does |
|---------|------|
| `neo init` | Creates the config repo at `configPath` from the template (with `repoUrl` as `origin`), writes `hardware-configuration.nix` and the settings, commits. Safe to run again |
| `neo generate-hardware` | Writes `configPath/hardware-configuration.nix` (`nixos-generate-config`, `--no-filesystems` when Disko is on) |
| `neo nuke` | Deletes everything in `configPath` except dotfiles (`.git`, …) and the `.neo-template` record. **Destructive.** Never on a server |

### `neo vm list|start|stop|rm|console|ssh`

Restore VMs: copies of a machine that `neo restore --vm NAME --on HOST` started from its backup as a QEMU/KVM VM (design: `docs/design/restore-vm.md`). Runs on your computer; each command calls the hidden `neo vm-host …` on the host over SSH (`--on local`: this computer, no SSH). `--on`: `local`, `user@host[:port]` or an ssh_config alias; leave it out when one host has a VM of that name.

| Command | Does |
|---------|------|
| `neo vm list [--on HOST] [--json]` | VMs on HOST (default: this computer and every host with a key file in `~/.config/neo/vm/`): name, phase `installing`/`installed`, state, SSH port, uptime |
| `neo vm start NAME [--force] [--key KEY]` | Refuses when the original answers over SSH with its own host key (unless `--force`), decrypts the disk key with your admin key, starts the VM from its disk |
| `neo vm stop NAME [--now]` | ACPI power button, up to 180 s, then off. `--now`: off at once |
| `neo vm rm NAME [--yes]` | Stops it, deletes the encrypted disk, the state and both key files. Asks unless `--yes` |
| `neo vm console NAME` | Serial console (`socat`); Ctrl-] leaves it |
| `neo vm ssh NAME [--user U] [-- CMD…]` | `ssh -J HOST -p <port> homeserver@127.0.0.1`, host key checked against the escrowed one |

Facts for debugging on the host: unit `neo-vm-<name>` (`systemctl --user status neo-vm-<name>`), state `/var/lib/neo-vm/<name>/` on a Neo host (`core.vmHost`), else `~/.local/state/neo/vm/<name>/` (`disk.qcow2`, `efi-vars.fd`, `vm.json`, `<name>.key.age`), runtime `$XDG_RUNTIME_DIR/neo-vm/<name>/` (`qmp.sock`, `console.sock`, `console.log`, `qemu.log`). The disk key is never on the host's disk; after a host reboot the VM stays down until `neo vm start`. A VM in phase `installing` is a restore that did not finish: `neo vm rm` it and restore again.

## Security scan

Only when `services.security` is on. `scan` and `triage` run as root (the timer and the web page run `neo-security-scan.service`).

| Command | Does |
|---------|------|
| `neo security scan [--no-ai] [--no-nix] [--no-images] [--system PATH] [--request FILE]` | Scans the system and every container image, then the AI review |
| `neo security triage [--all]` | Reviews the last scan again without scanning; `--all` also re-reviews findings with an AI verdict |
| `neo security show [--all]` | Prints the last report; `--all` includes harmless findings |
| `neo security accept <ID> [--reason TEXT]` | Marks a finding as not relevant here; kept across scans |
| `neo security reset <ID>` | Forgets the verdict; the next review looks again |
| `neo security serve` | Serves the report page (`neo-security-web`; `ROCKET_ADDRESS` / `ROCKET_PORT`) |

For a run on demand: `sudo systemctl start neo-security-scan`.

## Other commands

| Command | Does |
|---------|------|
| `neo web` | Starts the web UI against `configPath` (`ROCKET_ADDRESS` / `ROCKET_PORT`). On a server it already runs as `neo-web` on `127.0.0.1:8091` |
| `neo completions bash\|zsh\|fish\|elvish\|powershell` | Prints the tab completion script. The Nix package installs them already |
| `neo docker-ledger …`, `neo backup-store …` | Hidden, internal: the image ledger of the docker updater, the backup store's rescue portal (root). `neo backup-store list [--json]` runs as any user |

## On-server helpers (not `neo` subcommands)

| Command | Does |
|---------|------|
| `neo-restart-required [--json]` | Prints why a restart is due: `system` (boot default ahead of the running system), `kernel`, `docker` (dockerd runs an older `daemon.json`), `trigger:<id>` (a service asked for one). Exit 0 = restart due, 1 = not. JSON: `{"required","system","reasons"}` |
| `sudo neo-docker-rollback [--previous \| --at TIME] [--image REF]… [--unit UNIT]… [--no-restart]` | Returns containers to an earlier image. `--previous` (default): the version before the current one; without `--image`/`--unit` every image the last update changed. `--at TIME` (RFC 3339 or epoch): what ran then; without a filter, every image. `--no-restart`: retag only. Settings stay; the next updater run moves forward again. Older servers have another interface (`--all`, `--image`, `--manifest`): read its `--help` |
| `neo-restart-check record\|forget\|verify` | The check after an update restart; `verify` runs it now (the timer `neo-auto-update-verify` runs it after boot) |
| `neo-hermes-supervise system\|docker\|restart` | Has Hermes review the last system update, container update or restart (when `superviseUpdates` is on) |

The flags of `neo-docker-rollback` and the others come from the server's own scripts. Check with `--help` on the server (`neo-restart-required` ignores `--help` and prints its status).
