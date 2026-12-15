# Neo CLI (optional)

**Most people never need this.** Day-to-day Neo is managed in the **web UI**: change settings, activate, done.

The `neo` command-line tool is for **install bootstrap**, automation, and **power users** who prefer a terminal. Product overview: [../README.md](../README.md). Install paths that mention the CLI: [INSTALL.md](INSTALL.md).

```bash
nix run github:madebydamo/neo#neo -- --help
# on a fully installed Neo host:
neo --help
```

## Errors and colors

An error prints as one red `Error:` line, followed by one `because:` line for each cause, the deepest cause last. When you answer a question such as "Type yes to continue" with anything but `yes`, the command prints a yellow `Stopped:` line instead, because that is not an error. Nothing after the question runs. Status lines start with a green `✓`, a yellow `!` or a red `✗`. Colors appear only on a terminal. `NO_COLOR=1` turns them off, and `CLICOLOR_FORCE=1` turns them on in a pipe.

## Tab completion

Tab completes subcommands, flags and fixed choices (for example `neo activate --mode <Tab>`). The `neo` package installs the scripts for bash, zsh and fish under `share/`, so it works with no setup:

- **On a Neo server**: bash, out of the box. zsh and fish load it once you turn that shell on in NixOS.
- **In the dev shell** (`nix develop`): bash and fish find it through `XDG_DATA_DIRS`, zsh (`nix develop --command zsh`) through `FPATH`. The completions come from the flake build of `neo`, so after a CLI change they update when you enter the shell again.
- **On any other machine** that installs the package (`nix profile install github:madebydamo/neo#neo`, `environment.systemPackages`, home-manager `home.packages`): the same, if your shell's completion system is on.

For a `neo` binary you installed another way, load the script yourself, for example in `~/.bashrc`:

```bash
source <(neo completions bash)
# zsh:  source <(neo completions zsh)
# fish: neo completions fish | source
```

## Global flags

| Flag / env | Purpose |
|------------|---------|
| `--config-path DIR` / `NEO_CONFIG_PATH` | Work on this config repo instead of the profile's `configPath`. |
| `--settings FILE` | Path to settings. Default: `/etc/neo/settings.toml` if present, else `./settings.toml`. A path that does not exist is ignored. |
| `--profile local \| server` | Which path profile to use. Default: `server` if `/etc/neo/settings.toml` exists, else `local`. Env: `NEO_PROFILE`. |
| `--section …` | Alias for `--profile` (`local` or `server`). Env: `NEO_SECTION`. |
| `--dry-run` | Print actions without applying. |
| `--neo-input` / `NEO_NEO_INPUT` | Override this profile's Neo input URL. |
| `--template` / `NEO_TEMPLATE` | Override this profile's template. |
| `--remote-url` / `NEO_REMOTE_URL` | Override the config repo URL (`repoUrl`). |
| `--nix-path` / `NIX_BINARY_PATH` | Nix binary. |
| `--sudo-path` / `SUDO_BINARY_PATH` | Sudo binary. |
| `--lock-wait SECONDS` / `NEO_LOCK_WAIT` | Wait for a conflicting operation instead of failing at once (default 0). |

## Operation locks

Commands that change the system take Neo's **system lock** exclusively: `activate`, `update`, `update-inputs`, `generation switch|boot`, `init`, `build`, `migrate`, `paste-settings`, `generate-hardware`, `nuke`, `secrets …` (`settings patch` takes it shared, like a web UI save). Only one of them runs at a time, and never while the web UI restores a snapshot, clears app data, repairs the Nix store, or restarts the machine. `docker-update <c>` locks only that container's unit. `web`, `edit`, `git` / `lg`, `generation list`, `restore` (it runs on an installer), `bootstrap` (it runs on your laptop) and `backup …` take no lock (the backup service serialises its own runs). A conflict fails right away with the holder, e.g. `Error: Blocked: Activation in progress (started 12:03)`; pass `--lock-wait 600` to wait instead. The scheduled system updater waits up to an hour. Locks are `flock`s under `/run/neo/locks` and are released when the process exits, even after a crash.

## Profiles and users

On a full install (`/etc/neo/settings.toml` present), commands re-exec as the `homeserver` user when needed and default to the **server** profile (`neo-cli.server.configPath`, `neo-cli.server.neoInput`). Laptop / `nix run` defaults to the **local** profile (`neo-cli.local.configPath`, default `./build`). `neoInput` and `template` are per profile. The server profile defaults to `github:madebydamo/neo` (`#homeserver` for the template). A laptop checkout (`git+file:` or a directory template) belongs under `[neo-cli.local]`. Shared keys (`repoUrl`, `defaultBranch`) stay under `[neo-cli]`. The git identity for config commits is `core.git.userName` / `core.git.userEmail`.

SSH to a finished host as **`homeserver@…`** for `neo`. **`admin@…`** uses the same keys; running `neo` there re-execs through `sudo -u homeserver`, which needs `core.hashedLinuxPassword`. There is no default password. See [INSTALL.md — first login](INSTALL.md#first-login). `nix run github:madebydamo/neo#neo` is currently **`x86_64-linux` only** (Mac / other laptops: [INSTALL.md](INSTALL.md#when-the-laptop-cannot-build-mac-live-usb-or-wrong-architecture)).

## Commands (summary)

| Command | Role |
|---------|------|
| `neo init` | Create the config repo at `configPath` from the template (with `repoUrl` as its `origin` remote), write hardware config and settings, commit |
| `neo web` | Start the web UI (also how laptop-side Path B config editing works) |
| `neo activate` | Build and apply **this** machine's config in a single Nix evaluation (activates the built closure directly). When SWAG certificate parameters changed, pre-stages the new certificate on port 80 while keeping live HTTPS up and aborts without switching on DNS/ACME failure (`--skip-cert-check` / `NEO_SKIP_CERT_CHECK` skips pre-flight). `--mode switch` (default) switches live; `--mode boot` (or `NEO_ACTIVATION_MODE=boot`) only sets the boot default. A system of another NixOS release is always only set as the boot default |
| `neo build` | Build the system and the test VM without switching; commit changes |
| `neo update` | Refresh the template files (see below), regenerate `flake.nix`, run `nix flake update`, then migrations. Updates all inputs by default; pass `--input <name>` (repeatable) to update only specific inputs (skips the template refresh unless `neo` is included) and `--activate` to build and switch in the same run |
| `neo update-inputs` | Regenerate `flake.nix` from settings (plugins, inputs) without updating the lock file |
| `neo generation list` | List system generations; the running one is marked `(current)` |
| `neo generation switch N` | Switch the running system to generation N |
| `neo generation boot N` | Make generation N the boot default (live after the next reboot). Neither command reverts the config repo: the next activation or update builds its settings again |
| `neo generate-hardware` | Write `hardware-configuration.nix` (adds `--no-filesystems` by itself when Disko is on) |
| `neo paste-settings` | Copy the loaded settings file into `configPath/settings.toml`. On a server the source is `/etc/neo/settings.toml` (the running settings), so it drops saved changes that are not activated yet |
| `neo nuke` | Delete everything except dotfiles (`.git`, …) in `configPath`, plus the `.neo-template` record so the next `init` writes all template files again (destructive; try `--dry-run` first) |
| `neo edit` | Open `configPath/settings.toml` in `vim` |
| `neo git` / `neo lg` | Open `lazygit` in the config repo |
| `neo migrate` | Apply settings migrations from older layouts (`update` runs it for you) |
| `neo docker-update <container>` | Pull the container's current image again and restart its `docker-<container>` unit (a `docker-` prefix in the name is dropped) |
| `neo docker-ledger reconcile\|gc\|select` | Internal (root, hidden): the docker updater's image ledger and image cleanup, driven by `neo-docker-updater` and `neo-docker-rollback` ([docker-image-retention](design/docker-image-retention.md)). Use `sudo neo-docker-rollback --previous\|--at TIME [--image REF]` to go back to an earlier app version |
| `neo secrets split` | Move secret settings from `settings.toml` into `secrets.yaml` (still plain text) |
| `neo secrets enable` | Encrypt them into `secrets.sops.yaml` for this machine's SSH host key and the ssh-ed25519 `authorizedKeys`, and escrow the host key in `identity.sops.yaml`. Run on the machine |
| `neo secrets disable` | Decrypt back into a plain `secrets.yaml` |
| `neo secrets rekey` | Re-encrypt for the current keys (after editing `authorizedKeys` by hand) |
| `neo bootstrap <dir>` | Install Neo on a new server from this computer: a wizard asks for the server (`root@IP`), name, domain, logins, disk and whether it has a public address (else it adds a tunnel on your streamproxy edge, `homeserver@…`, and activates it there), writes the config repo into `<dir>`, optionally opens `neo web` on it, then installs with `neo restore --data none` and waits for the web UI. Rerun with the same `<dir>` to change answers or retry. See [design/bootstrap.md](design/bootstrap.md) |
| `neo settings get <path>` / `neo settings patch` | Print one setting of `configPath/settings.toml` as JSON (`null` when unset), or apply changes read as JSON from stdin, like a web UI save (secrets go to the secrets file): `[{"set": {"path": ["services","x","enabled"], "value": true}}, {"unset": {"path": [...], "secret": false}}]` (`secret` is required). `--dry-run` prints the changes only. They apply at the next `neo activate` |
| `neo restore <repo>` | Reinstall a machine from its config repo and its backup, on a NixOS installer as root or from a laptop with `--host root@IP`. `<repo>` is a git URL, a checkout (its last commit), a bare repo, or a plain copy of the files without `.git`. Clone, restore the escrowed host key with `--key`, Disko, data, `nixos-install`. It reads the target's disks and asks for each configured disk that is not there; `--disk` and `--additional-disk MOUNT=DISK|none` answer it beforehand. `--check`, `--data none`, `--data-from`, `--no-install`, `--config`, `--build-on client` (with `--host`: build the system on this computer and copy it in). See [Rebuild a machine](INSTALL.md#rebuild-a-machine-from-its-config-repo) |
| `neo restore --from-backup <backup>` | The same with the config repo taken out of the backup (`user@host:folder`, `ssh://user@host:port/folder`, or a mounted folder); an encrypted backup opens with `--key`. With a repo argument, only the data comes from that backup |
| `neo restore <repo> --vm [name] --on <host>` | Restore into a new QEMU/KVM VM on `<host>` (`user@host[:port]`, an ssh_config alias or `local`) instead of a machine. Refuses while `--original <login>` answers with the machine's own host key (`--force`). The VM's settings get one commit on the local branch `vm/<name>` and its repo refuses pushes. This computer builds the system and copies it into the VM, so it needs Nix. `--memory` (default 8G), `--cores`, `--disk-size`, `--ssh-port`, `--forward HOST:GUEST`, `--backup-dir PATH` (a folder on the host, shared read-only; the data comes from it only), `--keep-on-failure`. See [RESTORE.md](RESTORE.md#restore-into-a-vm) and [design/restore-vm.md](design/restore-vm.md) |
| `neo restore --from-store <login>` | Restore from a backup store over your normal SSH login to its server (`user@host`, `ssh://user@host:port`, an ssh_config alias), for when its web address is down. Lists the store's servers, says which of your keys opens which, picks one (`--client <name>`, or the only one your keys open, or asks) and takes its config repo out of the backup. With a repo, each store destination of that store is read over SSH first. Repeatable. With `--host`: `--store-via auto\|direct\|relay` (default `auto`: the new machine logs in itself with your agent, else the data goes through this computer). `--from-backup ssh+store://<name>@<login>/<folder>` is the explicit form. See [design/backup-store-ssh.md](design/backup-store-ssh.md) |
| `neo backup extract-config <backup>` | Copy the config repo out of an encrypted or plain-files backup into `--out` (default `./neo-config`), with `--key` (and `--backup-key` for the SSH login). A `--key` with a passphrase must be in your SSH agent (`ssh-add`): the backup logins run in batch mode and cannot ask for it. `--from-store <login> [--client <name>]` instead of `<backup>` reads it from a backup store over SSH |
| `neo backup list --from-store <login>` | What a backup store holds (servers, format, versions, size, last backup) and which of your keys (`--key`, `~/.ssh/*.pub`, your agent) can restore each. Repeatable |
| `neo backup-store list [--json]` | On the store's server, as any user: what the store holds, who can restore it, and the store's SSH port and host key. `neo restore --from-store` reads `--json` |
| `neo security scan` | Security scan (`services.security`), as root: vulnxscan over the system, Trivy over every container image, grouping, then the AI review. `--no-ai`, `--no-nix`, `--no-images`. The timer, the page's Check now and (with `scanAfterUpdates`) the update hooks run it as `neo-security-scan.service` |
| `neo security triage` | Review the last scan again without scanning (`--all` also re-reviews findings that have an AI verdict) |
| `neo security show` | Print the last report (`--all` includes harmless findings) |
| `neo security accept <id>` / `reset <id>` | Mark a finding as not relevant here (`--reason`), kept across scans and later versions of the package; or undo that / have the AI review it again at the next check. Same as the buttons on the report page (`decisions.json`) |
| `neo completions bash\|zsh\|fish\|elvish\|powershell` | Print the tab completion script for that shell (see [Tab completion](#tab-completion)) |
| `neo backup rotate-key` | Encrypted backup, on the server: every encrypted destination gets a new key and a new full backup, then the old one is deleted (runs as `backup-rotate-key.service`) |
| `neo vm list\|start\|stop\|rm\|console\|ssh` | Restore VMs: copies of a machine that `neo restore --vm` started from its backup on a VM host. See [VMs](#vms) |

**Do not** `activate` a remote machine's config from your laptop. Use [nixos-anywhere](INSTALL.md#path-b--install-from-your-laptop-nixos-anywhere) for the first install, then activate **on** the server (or use Activate in the web UI there).

## VMs

`neo restore --vm NAME --on HOST` starts a machine from its backup as a QEMU/KVM VM on a VM host ([design/restore-vm.md](design/restore-vm.md)). `neo vm` runs those VMs afterwards. `HOST` is `local` (this computer, no SSH), `user@host[:port]` or an ssh_config alias. Leave out `--on` when only one host has a VM of that name.

| Command | Does |
|---------|------|
| `neo vm list [--on HOST] [--json]` | Every VM on HOST, else on this computer and every host you made a VM on: host, name, phase (`installing`, `installed`), state, SSH port, uptime |
| `neo vm start NAME [--on HOST] [--force] [--key KEY]` | Checks that the original machine does not answer over SSH with its own host key (`--force` skips it), opens the disk key with your admin key (`--key`, default `~/.ssh/id_ed25519`) and starts the VM from its encrypted disk |
| `neo vm stop NAME [--on HOST] [--now]` | Presses the VM's power button and waits up to 180 s, then turns it off. `--now` turns it off at once |
| `neo vm rm NAME [--on HOST] [--yes]` | Stops the VM and deletes its encrypted disk, its state and both copies of its key file. Asks first unless `--yes` |
| `neo vm console NAME [--on HOST]` | The serial console. Ctrl-] leaves it |
| `neo vm ssh NAME [--on HOST] [--user U] [-- CMD…]` | SSH into the VM as `homeserver` (or `U`), through the host (`ssh -J`). The host key must be the machine's escrowed one |

What to know:

- **The host.** A Linux machine with `/dev/kvm`, x86_64, with Nix. QEMU, OVMF and the installer image come from the package `neo-vm-runtime`, which the client copies with `nix copy`; nothing is installed by hand. The VM is a `systemd-run --user` unit `neo-vm-<name>` of the login user, so the user needs lingering (`loginctl enable-linger`) on a remote host. On a Neo host, **Run restore VMs** (`core.vmHost.enabled`) sets that up for `homeserver`; the disks go to **VM folder** (`core.vmHost.stateDir`, default `/var/lib/neo-vm`). Elsewhere they go to `~/.local/state/neo/vm/<name>/`.
- **The disk is encrypted** (qcow2 with QEMU's LUKS). Its key is in an age file, encrypted to your admin key and every ssh-ed25519 key in `core.ssh.authorizedKeys` (the same keys that open the backup). One copy is next to the disk on the host, one is in `~/.config/neo/vm/<host>/<name>.key.age` on the computer that made the VM. `neo vm start` decrypts it on your computer and sends it to QEMU on the host over SSH. It never touches the host's disk, so after a host reboot the VM stays down until someone runs `neo vm start`.
- **Ports.** Only loopback forwards on the host: SSH on the first free port in 22220–22299 (`--ssh-port`), more with `--forward HOST:GUEST`. The monitor is a QMP socket under `$XDG_RUNTIME_DIR/neo-vm/<name>/`.
- **Locks.** `start`, `stop` and `rm` take the lock `vm/<name>` on the host; a restore holds it until it is done. `list`, `console` and `ssh` take none.

## Template files and your own modules

`neo init` and `neo update` keep a verbatim copy of what the homeserver template provided in `.neo-template/`, a local record that `.gitignore` keeps out of the repo. An update rolls those files back and applies the current template:

- a template file you did not touch is replaced, or removed when the template dropped it;
- a template file you edited is merged with the template's change (three-way, `git merge-file`). If the two collide, your version stays and the template's lands next to it as `<file>.neo-new` (the update warns); merge it by hand, and the next update is clean again;
- every other file is left alone, so machine-specific modules can live directly in the config repo, e.g. `modules/machine.nix` (import-tree loads every `.nix` under `modules/`).

`flake.nix` is regenerated by `write-flake`, not taken from the template. Every command that runs `write-flake` (`init`, `build`, `activate`, `update`, `update-inputs`) then locks the inputs again (`nix flake metadata`), so `flake.lock` names the same source as `flake.nix` (`git+file:` for a local Neo checkout, not the GitHub lock of the template). Nix cannot lock a local checkout with uncommitted changes: then `flake.lock` leaves that input out, with a warning, and every build reads the checkout as it is. Commit the checkout and build again to lock it at that commit.

## Typical power-user flows

```bash
neo web                    # UI
neo update && neo activate
neo --dry-run activate
neo activate --mode boot   # build + boot default only; reboot later (manual)
neo generation list
neo generation boot 41     # boot into generation 41 after the next reboot
```

The web UI does the same under **Versioning**: switch to a generation, or **Boot into generation N** (sets the boot default and restarts). **Settings → Power** restarts or shuts down the machine.

Scheduled system-updater uses `services.system-updater.activationMode` (`switch` or `boot`). With `activationMode = "boot"`, `rebootAfterBoot` (default true) schedules a delayed host restart after a successful run that advanced the system profile, so the new generation becomes live; set it false to leave the reboot to you. Interactive `neo activate` and web Activate stay on live switch unless you pass `--mode` / `NEO_ACTIVATION_MODE`, and never restart the host because of this option.

Some updates take full effect only after a restart: a new Linux kernel or kernel boot options, Docker still running with older settings, or a service or plugin that asked for one. `neo-restart-required` lists the reasons (exit 0 when a restart is due, `--json` for scripts); `neo activate` prints them and **Settings → Power** shows them next to the Restart button. In `switch` mode the scheduled updater restarts the server for them about a minute after the update when `rebootWhenRequired` is on (default), at most once per version and reasons.

Operating a server from another computer (SSH as `homeserver@…`, logs, units, update runs, rollbacks): the `neo-admin` agent skill, [../agent/skills/neo-admin/SKILL.md](../agent/skills/neo-admin/SKILL.md), with the full command reference in [references/cli.md](../agent/skills/neo-admin/references/cli.md).

Developers building Neo itself: [AGENTS.md](../AGENTS.md).
