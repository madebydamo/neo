# Restore a machine into a VM (`neo restore --vm`)

Status: design (2026-12-14), not built. Extends [backup-restore.md](backup-restore.md) §4,
[backup-store-ssh.md](backup-store-ssh.md) and [bootstrap.md](bootstrap.md). The client config
(`~/.config/neo/config.toml`, machine entries with `ssh`, `repo`, `store`, `vmHost`) comes from
[cluster-cli.md](cluster-cli.md).

## Answer

```bash
neo restore --vm wohlen --on brugg
```

- One command on a laptop starts `wohlen` from its backup as a QEMU/KVM VM on `brugg`.
- The VM host boots a Neo-built NixOS installer (direct kernel boot) on an empty, LUKS-encrypted
  qcow2 image. A user-mode NAT port forward on `127.0.0.1` gives SSH to the installer.
- The client opens an SSH tunnel to that port. Then the existing `restore::remote::run` runs
  against `root@127.0.0.1:<tunnel port>`. There is one restore path; the VM adds no second one.
- After the install, QEMU exits instead of rebooting. The host starts the VM again from its disk
  under OVMF (UEFI).
- The disk key exists on the client (age-encrypted to the admin key) and in host RAM only. After a
  host reboot the VM stays down until `neo vm start wohlen` sends the key again.
- The VM's settings get one commit on a local branch `vm/<name>` with `core.vmCopy.enabled = true`
  and the VM disk layout. Pushes from that repo are refused, so origin never sees VM changes.
- The restore refuses when the original answers over SSH with its own host key, unless `--force`.

## 1. Problem

A machine is lost (fire, theft, broken board). New hardware takes days. The backup and the config
repo exist, and another machine (a Neo server, or the operator's laptop) has spare CPU, RAM and
disk. The operator wants the services back now, on the same domain, from one command.

`neo restore --host root@IP` already rebuilds a machine on any Linux reachable as root. A VM only
needs a machine that root can reach and that boots from the restored disk afterwards. This design
gives that machine and changes the restore as little as possible.

## 2. Decided before this design

These are the user's decisions. This doc does not reopen them.

- Boot an installer on an empty disk image with an SSH port forward, then run the existing
  remote restore. No direct-boot `nixos-vm`, no shared host `/nix/store` in this round.
- qcow2 with QEMU's built-in LUKS (`encrypt.format=luks`, `--object secret`). The key is in host
  RAM (tmpfs, 0600) and on the client, never on the host disk. No TPM.
- Start fully live (rathole, backups, Tailscale, NetBird on). Refuse when the original answers
  over SSH, unless `--force`. Fencing is Phase 3.
- QEMU user-mode NAT with host port forwards. Public traffic comes through rathole. No bridge.
- Any Linux with `/dev/kvm` reachable over SSH can host, the local laptop too. QEMU comes from
  Nix; the host installs nothing by hand.
- Lifecycle: `neo vm list|start|stop|rm|console|ssh`. State per VM in a directory on the host.

## 3. Command surface

**Choice: `neo restore --vm [NAME] --on HOST`.** It is a restore with a different target, so it
takes every `RestoreArgs` flag as is (repo, `--from-backup`, `--from-store`, `--key`,
`--data-from`, `--disko`, `--check`). The exhaustive pattern in `forwarded_argv` and the test
`flags_are_forwarded_or_client_only` then force every new flag to be classified. A separate
`neo vm restore` would need a copy of those flags. `neo vm` holds only the lifecycle of VMs that
exist.

| Flag | Default | Meaning |
|------|---------|---------|
| `--vm [NAME]` | the repo's `core.hostname` | Restore into a VM. With a cluster config, `NAME` is the machine entry; its `repo` and `store` fill the repo and `--from-store` when not given. |
| `--on HOST` | required | A cluster machine with `vmHost = true`, `user@host[:port]`, an ssh_config alias, or `local`. |
| `--original LOGIN` | the machine's cluster `ssh` | Where the alive check looks for the original. |
| `--force` | off | Restore (and later start) even when the original answers. |
| `--memory SIZE` | `8G` | Guest RAM. Preflight refuses more than the host's `MemAvailable` minus 2 GiB. |
| `--cores N` | `4` | Guest vCPUs, at most the host's CPU count. |
| `--disk-size SIZE` | see below | Virtual size of the main disk image. |
| `--ssh-port PORT` | first free in 22220–22299 | Host port (on `127.0.0.1`) forwarded to guest port 22. |
| `--forward HOST:GUEST` | none | More loopback forwards, e.g. `8443:443` for a test with `curl --resolve`. Repeatable. |
| `--backup-dir PATH` | none | A backup folder on the VM host, shared read-only into the installer (§10). |
| `--keep-on-failure` | off | Keep the image and both key copies after a failed restore. |

Without a cluster config the same command works with explicit flags:
`neo restore ./wohlen-config --vm wohlen --on homeserver@brugg --original homeserver@wohlen`.

**Disk size.** qcow2 is thin, so the virtual size costs nothing until the guest writes. The
default is the larger of 128 GiB and twice the data size of the backup, rounded up to 64 GiB. The
data size comes from the cheap source where one exists: `du -sb` over SSH for `files`,
`restic stats latest --mode restore-size` for `encrypted`, the store listing for a store. When no
size is known the default is 256 GiB and the plan says so. The preflight refuses when the host's
free space in the state directory is less than 1.2 × data size + 30 GiB (Nix store, Docker
images), unless `--force`.

**Ports.** All forwards bind `127.0.0.1` on the host, so no firewall port opens and no
`neo.exposure.ports` entry is needed. The SSH port is chosen on the host: the first port in
22220–22299 that no VM's metadata uses and that `bind` accepts. This range avoids the dev VM's
SSH `:2222`. QEMU's monitor is a QMP unix socket, never TCP, so the dev VM's `:4444` is not
touched.

## 4. Who runs what where

```
client (laptop)                          VM host (brugg or the laptop)               guest
───────────────                          ─────────────────────────────               ─────
neo restore --vm ─ ssh ──────────────▶   neo vm-host create (lock vm/<name>)
                                         qemu-img create (LUKS)  key in $XDG_RUNTIME_DIR
                                         systemd-run --user qemu -kernel installer ─▶ installer, sshd
ssh -L <local>:127.0.0.1:<sshport> ─▶    hostfwd 127.0.0.1:<sshport> ───────────────▶ :22
restore::remote::run root@127.0.0.1:<local> ═══ through the tunnel ════════════════▶ neo restore (local mode)
                                         qemu exits (-no-reboot)  ◀──────────────── reboot after install
neo vm start (key again) ─ ssh ──────▶   qemu, OVMF, boots disk ────────────────────▶ restored Neo
```

The host side is the same `neo` binary, run as a hidden subcommand `neo vm-host …` over SSH.
For `--on local` the client calls the same code in process. The client copies its own neo and
the VM runtime (§8) to the host with `nix copy` first.

## 5. The flow, step by step

| # | Who | Where | What |
|---|-----|-------|------|
| 1 | client | laptop | Resolve the machine: cluster entry or flags. Stage the repo (or extract it from the backup, as `remote::run` does today). Read `core.hostname`, the recorded host key (`core.secrets.hostKey`), the disko settings. |
| 2 | client | laptop | **Alive check** (§13). Stop here when the original answers, unless `--force`. |
| 3 | client | laptop | Take the client lock `vm/<host>/<name>` (§12). |
| 4 | client → host | host | `nix copy` neo and `neo-vm-runtime` to the host. `neo vm-host preflight`: `/dev/kvm` read/write, user lingering, free RAM, CPUs, free disk, a free SSH port, no VM with that name. |
| 5 | client | laptop | Print the plan (sizes, ports, source, the VM profile changes from §9). Ask once, unless `--yes`. |
| 6 | client | laptop | Make the disk key: 32 random bytes, base64. Write `~/.config/neo/vm/<host>/<name>.key.age` (§7) before anything else, so a crash cannot lose it. |
| 7 | client → host | host | `neo vm-host create <name> --hold` with the key on stdin. It takes the host lock `vm/<name>`, writes the key to `$XDG_RUNTIME_DIR/neo-vm/<name>/disk.key` (0600), runs `qemu-img create` (LUKS), copies the OVMF vars template, writes `vm.json` (phase `installing`) and starts the unit in installer mode (§6). It prints `READY <sshport>` and holds the lock until its stdin closes. |
| 8 | host | host | After QMP reports `running`, the host removes `disk.key`. The key now lives in QEMU's memory only. |
| 9 | client | laptop | `ssh -N -L <local>:127.0.0.1:<sshport> <host>` (not for `local`). Poll `root@127.0.0.1:<local>` with the admin key until `INSTALLER_TEST` passes (10 min timeout). |
| 10 | client | laptop | With `--backup-dir`: mount the 9p share in the installer (§10). |
| 11 | client | laptop | Apply the VM profile to the staged repo (§9): one commit on branch `vm/<name>`. |
| 12 | client | laptop | Call `restore::remote::run` with: `host = root@127.0.0.1:<local>`, `repo` = the staged checkout, `origin` = the real origin, `disk = /dev/disk/by-id/virtio-neo-main`, every additional disk `MOUNT=none`, `--disko` when the config has none (§9), `--yes` (step 5 asked), `--reboot`, and the hidden `--vm-copy <name>`. `ensure_installer` sees an installer and skips kexec. |
| 13 | guest | guest | Unchanged local mode: hardware config (`nixos-generate-config --no-filesystems` detects QEMU and writes the qemu-guest profile), Disko on the virtio disk, data from the backup, repo, host key from the escrow, `nixos-install`, shred keys, umount, `zpool export`, reboot. |
| 14 | host | host | QEMU runs with `-no-reboot`, so the guest reboot ends the process. The unit ends with success. |
| 15 | client → host | host | `neo vm-host start <name>` in disk mode, key on stdin (same as `neo vm start`). Phase becomes `installed`. The hold from step 7 ends. |
| 16 | client | laptop | Wait for `homeserver@` over the tunnel, then for `https://neo.<domain>/` (200/302/401, pinned with `--resolve` like bootstrap). Print the VM name, host, SSH command and URL. |

**Failure.** Any error after step 7 stops the unit, removes the host key file and the state
directory, and deletes the client key file. With `--keep-on-failure` the image and the client key
stay; `neo vm rm` removes them later. The backup is never written by a failed run.

## 6. The installer image

Three ways were possible:

| Way | Verdict |
|-----|---------|
| nixos-anywhere kexec from a running Linux | Needs a running Linux in the VM first. The disk is empty, so something else must boot anyway. |
| The official minimal ISO | Has no SSH key. Getting one in needs the console (typing) or SMBIOS credentials it does not read reliably. A download per run. |
| **A Neo-built netboot image, direct kernel boot** | Recommended. |

The image is `nixpkgs/nixos/modules/installer/netboot/netboot-minimal.nix` on Neo's pinned
nixpkgs, built as part of `neo-vm-runtime`: the kernel, `netbootRamdisk` and a file with the
kernel command line (`init=…/init` plus `console=ttyS0`). It has ZFS, `nixos-install` and a root on
tmpfs/overlay, so `INSTALLER_TEST` passes. Neo adds three things:

- `sshd` on, root login with keys only.
- A oneshot unit before `sshd` that reads `/sys/firmware/qemu_fw_cfg/by_name/opt/neo/authorized_keys/raw`
  (module `qemu_fw_cfg`) into `/root/.ssh/authorized_keys`. The host passes the admin public key
  with `-fw_cfg name=opt/neo/authorized_keys,string=<key>`. A public key may be on the command
  line.
- The 9p modules for `--backup-dir`.

The same image works on every host and needs no network. Installer mode adds
`-kernel`, `-initrd`, `-append` and `-no-reboot` to the disk-mode command line; QEMU loads the
kernel through OVMF, so both modes use the same firmware and the same EFI vars file.

## 7. The encrypted disk and its key

**Image.** `qemu-img create -f qcow2 --object secret,id=k0,file=<key>,format=base64
-o encrypt.format=luks,encrypt.key-secret=k0 disk.qcow2 <size>`. The guest sees a plain virtio
disk with `serial=neo-main`, so it is `/dev/disk/by-id/virtio-neo-main` (stable, unlike
`/dev/vda` when a second disk comes later). qcow2 metadata stays plain: it shows which clusters
are used, not their content.

**On the QEMU command line** there is only the key file's path:
`-object secret,id=k0,file=$XDG_RUNTIME_DIR/neo-vm/<name>/disk.key,format=base64` and
`-blockdev driver=qcow2,…,encrypt.key-secret=k0`. The key reaches the host on the stdin of the SSH
command (`umask 077`), never in argv or the environment. The file is removed when QMP reports
`running` (§5 step 8). Each start sends it again.

**On the client**, `~/.config/neo/vm/<host>/<name>.key.age`, encrypted with age to the admin
ssh-ed25519 public key (the `--key` of the restore) and to every ssh-ed25519 key in the machine's
`core.ssh.authorizedKeys`, the same recipients as `neo-backup.age`. Reasons:

- It survives client restarts and lives next to the cluster config.
- It opens with the key the operator already holds for the restore. A copy of the file works on
  another admin's laptop.
- Losing it loses the VM only: `neo vm rm` and run the restore again. The backup and its keys are
  not involved.

A key derived from an SSH signature (no file at all) was rejected: it ties the VM to one key, it
breaks on key rotation, and anything with access to the agent can make it again.

## 8. VM host runner and `neo vm` lifecycle

**Runtime.** A new package `neo-vm-runtime` (x86_64-linux): `qemu_kvm` (`qemu-system-x86_64`,
`qemu-img`), `OVMF.fd`, `socat` and the installer image. It is not in the `neo` wrapper's closure,
so servers do not carry QEMU. The client builds it from the same Neo flake revision as itself
and copies it with `nix copy --to ssh-ng://<host>` (`homeserver` is a Nix trusted user on Neo
hosts). On `local` it is only built.

**Unit.** Every host runs the VM as a transient **user** unit of the login user:
`systemd-run --user --unit=neo-vm-<name> --collect -p KillMode=mixed …/qemu-system-x86_64 …`.

- No root and no sudo password are needed. On the laptop it is the desktop user; on a Neo host
  `homeserver`.
- NixOS activation does not touch transient user units, so `neo activate` on the host never
  restarts the VM.
- A host reboot removes the unit and `$XDG_RUNTIME_DIR`. The VM stays down, as decided.
- It needs lingering (the unit outlives the SSH session) and access to `/dev/kvm`. On a Neo host
  a new setting `core.vmHost.enabled` adds `homeserver` to `kvm` and turns on lingering. On other
  Linux the preflight prints the two commands (`usermod -aG kvm`, `loginctl enable-linger`).

**State** on the host, per VM:

| Path | Content |
|------|---------|
| `${XDG_STATE_HOME:-~/.local/state}/neo/vm/<name>/disk.qcow2` | the encrypted image |
| `…/efi-vars.fd` | copy of the OVMF vars template |
| `…/vm.json` | name, machine, phase (`installing`, `installed`), memory, cores, disk size, SSH port, forwards, runtime store path, original login (for the alive check), creation time. No secrets. |
| `$XDG_RUNTIME_DIR/neo-vm/<name>/qmp.sock` | QMP monitor |
| `$XDG_RUNTIME_DIR/neo-vm/<name>/console.sock` | serial console |
| `$XDG_RUNTIME_DIR/neo-vm/<name>/disk.key` | the key, only while QEMU starts |

The state directory is outside `volumes.root`, so the host's own backup does not copy a VM image.
Images on a Neo host share the root filesystem with `/nix`; see Open questions.

**Commands** (client; each runs `neo vm-host <cmd>` on the host over SSH):

| Command | Does |
|---------|------|
| `neo vm list [--on HOST]` | Every VM on HOST, or on all `vmHost` machines and `local`: name, phase, unit state, SSH port, uptime. |
| `neo vm start NAME [--on HOST] [--force]` | Alive check again, then decrypt the client key file and start in disk mode. |
| `neo vm stop NAME` | QMP `system_powerdown`, wait up to 180 s, then QMP `quit`. |
| `neo vm rm NAME [--yes]` | Stop, remove the runtime directory, delete the image and the state directory, delete the client key file. |
| `neo vm console NAME` | `ssh -t HOST socat -,raw,echo=0 UNIX-CONNECT:…/console.sock`. |
| `neo vm ssh NAME [-- CMD]` | `ssh -J HOST -p <port> homeserver@127.0.0.1`, host key checked against the escrowed one. |

`HOST` may be left out when only one host has a VM of that name.

## 9. Hardware differences and the VM profile

The restore must make the config fit the VM without changing the real machine's config on
origin. The rule:

1. **All differences are settings.** The client writes them into the staged `settings.toml` with
   `toml_edit`, the way `stage_and_adapt` writes `--disko` today, and commits them as one commit
   `vm: run <name> as a VM on <host>` on a new local branch `vm/<name>`. `settings.toml` stays the
   one source of truth; the web UI shows the VM values as normal values.
2. **The marker is a setting.** `core.vmCopy = { enabled = true; vmHost = "<host>"; }` (new
   option, Advanced group). It adds `services.qemuGuest`, `console=ttyS0,115200` for
   `neo vm console`, and a web UI banner "This is a copy of <hostname> running as a VM on
   <host>". It changes nothing else, so the VM runs the same system as the original.
3. **The repo cannot push.** The hidden flag `--vm-copy <name>` makes `install_repo` set
   `remote.origin.pushurl` to `neo-vm-copy:refused` and install a `pre-push` hook that fails with
   "This config is a VM copy of <hostname>; push from the real machine". Fetch stays, so
   `git log origin/HEAD..vm/<name>` shows exactly what the VM changed. Neo never pushes on its own
   today; this stops a person or Hermes from doing it.
4. The guest's own restore commit (`restore: hardware-configuration.nix …`) lands on the same
   branch, as on real hardware.

What the VM commit changes:

| Area | Real machine | VM |
|------|--------------|----|
| Main disk | `disko.mainDisk` | `/dev/disk/by-id/virtio-neo-main` (through `--disk`) |
| Additional disks | `disko.additionalDisks` | every one `MOUNT=none`; their data lands on the main disk when it is under `volumes.root` and in the backup |
| Disk layout | `disko.filesystem` zfs or ext4 | the same. When Disko is off, `--disko ext4` (the VM disk is empty, so Disko is always safe there) |
| Boot | GRUB, UEFI removable path and BIOS when EF02 exists | the same layout; OVMF boots the removable path. `boot_entry` warns only. |
| Hardware config | the repo's | generated in the guest (qemu-guest profile, virtio modules) |
| Static LAN address | `services.pihole.localIP` | `10.0.2.15` (QEMU's guest address), so the Pi-hole assertions still hold |
| GPU / QSV / NVIDIA | plugin settings, `--device /dev/dri` | not handled in Phase 2: the plan lists containers whose `extraOptions` name `/dev/dri` or `/dev/nvidia*`; they fail to start (Open questions) |
| `core.hostname`, domain, host key, secrets | | unchanged: the VM *is* the machine for the outside world |

**Failback** (Phase 3). The VM writes its backups to the original's destinations, so a later
restore onto real hardware gets the VM's repo. That restore must revert the commits whose subject
starts with `vm:` and drop `core.vmCopy`, and keep every later change. It reads them from the
branch `vm/<name>`.

## 10. Backup sources

| Source | How the guest reads it |
|--------|------------------------|
| SSH destination (`user@host:folder`, from the settings or `--from-backup`) | Directly, out through QEMU NAT, with the escrowed host key or `--backup-key`. Unchanged. |
| Backup store (`--from-store`, or a store destination) | Unchanged `remote_store`: `direct` (agent forwarded through the tunnel) or `relay` (`ssh -R` over the same tunnel). |
| A folder on the VM host (`--backup-dir PATH`) | QEMU `-virtfs local,path=PATH,mount_tag=neobackup,security_model=none,readonly=on` in installer mode only. The client mounts it at `/run/neo-backup-share` in the installer and passes `--data-from /run/neo-backup-share`. Works for `files` and `encrypted`; for `zfs` see Open questions. |

The guest could also reach a host folder as `user@10.0.2.2:folder` (QEMU maps `10.0.2.2` to the
host's loopback). That needs an sshd on the host and a key the host accepts, so the share is the
default. Without a repo, the client takes the config out of `--backup-dir` itself: on `local` it
reads the folder, on a remote host it reads it over its own SSH login as `host:PATH`.

## 11. Security

- **Keys into the guest.** The admin key and the backup key go into the installer's RAM
  (`/root/neo-restore`, tmpfs) as today and are shredded by `--shred-key`. The escrowed host key
  is written only to the target, which is the encrypted image. Nothing goes to the host's disk.
- **Disk key.** Client: age file. Host: stdin → tmpfs file (0600, directory 0700) → QEMU memory;
  the file is gone once QEMU runs. Never in argv, the environment, `vm.json`, the journal or
  `systemd-run` properties.
- **Host swap.** Guest RAM and the tmpfs file can be swapped out. The preflight warns when the
  host has swap that is not zram or dm-crypt. QEMU memory locking is an open question.
- **Who can read it.** Anyone with the host login user (or root) can read QEMU's memory while the
  VM runs. The design protects the image at rest (stolen disk, host backup, a host reboot), not a
  running VM from its own host.
- **Ports.** Loopback forwards only. The guest's own firewall, tinyauth and SWAG are unchanged.
- **Cleanup.** A failed run removes the key file, the image and the client key (§5). `neo vm rm`
  shreds the runtime key file when one exists (`shred -u`; tmpfs, so mainly removal), deletes the
  image and the state directory, and removes the client key file.

## 12. Operation locks

`LockSpec` gets a scope `Scope::Vm(<name>)` (key `vm/<name>`). The lock root is `/run/neo/locks`
on a Neo host and `$XDG_RUNTIME_DIR/neo/locks` elsewhere (new: the root comes from
`utils::locks`, not a constant, when `/run/neo/locks` is not writable).

| Operation | Where | Scopes |
|-----------|-------|--------|
| `neo restore --vm` | client | `vm/<host>/<name>` exclusive, the whole run |
| `vm-host create --hold` | host | `vm/<name>` exclusive until the client closes stdin (end of the restore or a lost client) |
| `vm-host start`, `stop`, `rm` | host | `vm/<name>` exclusive |
| `list`, `console`, `ssh` | host | none (read only) |

A lost client ends the hold, so the phase stays `installing`. `neo vm start` refuses an
`installing` VM; `neo vm rm` removes it. The phase is status, not a lock. VM operations do not
take `system`: an activation of the host does not touch the VM.

## 13. The original still alive

**Phase 2 check** (restore and every `neo vm start`):

1. The address: `--original`, else the cluster `ssh` field, else the plan says "not checked" and
   `--force` is required.
2. `ssh-keyscan -T 10 -t ed25519` on that address. When the key matches the recorded host key
   (`core.secrets.hostKey`, or the escrow), the original is alive: refuse. When there is no
   recorded key, any SSH answer there counts as alive.
3. A warning only: `https://neo.<domain>/` answers. That may be the original or the edge's error
   page; it is shown, not decided on.

`--force` skips the refusal and prints the three risks below.

**Remaining risks (Phase 3 fencing):**

- **rathole.** Two clients with the same tunnel name and token: the edge keeps flipping between
  them. Fence: the restore rotates the tunnel token on the edge with `neo settings patch` (as
  bootstrap does) and gives the new one to the VM only.
- **VPN identity.** Tailscale and NetBird state comes from appdata, so both run the same node
  identity. Fence: log the VM's node out and in again as a new node, or stop the original's.
- **Backups.** Both write to the same destinations as the same client. `files` with `--delete`
  makes the last writer win; `zfs` fails without a common snapshot; a store sees one client from
  two places. Fence: the VM starts with `services.backup` writing to a new folder
  (`<remotePath>-vm-<date>`) until the operator confirms the original is gone.

## 14. Test plan on the laptop

The laptop is NixOS with `/dev/kvm` and no QEMU in PATH. The dev VM (`just launch`) is the
original. It uses SSH `:2222` and the monitor `:4444`; the test uses 22220+ for the restore VM,
`2298` for a test sshd and `8443` for the web forward.

1. **A backup target on the laptop.** An unprivileged sshd as the desktop user:
   `sshd -D -f <dir>/sshd_config` with `ListenAddress 127.0.0.1:2298`, its own host key and an
   `AuthorizedKeysFile` that holds the dev VM's host public key. From the dev VM it is
   `10.0.2.2:2298` (QEMU maps it to the laptop's loopback). The restore VM reaches it the same
   way.
2. **Dev config.** In `build/settings.toml`: secrets on (so the host key is escrowed), backup on,
   `destinations.laptop` (`target = "ssh"`, `host = "10.0.2.2"`, `user = <desktop user>`,
   `extraOptions = "-p 2298"`, `remotePath = "neo-vm-test/files"`) and `destinations.laptop-enc`
   (the same, `format = "encrypted"`, `remotePath = "neo-vm-test/enc"`). `just launch`.
3. **Marker.** `just exec 'mkdir -p /var/neo/appdata/vmtest && head -c 48 /dev/urandom | base64 >
   /var/neo/appdata/vmtest/marker && cat /var/neo/appdata/vmtest/marker'`. Note the value (random
   base64 stays a literal in lz4, so ZFS compression does not hide it).
4. **Backup.** `just exec 'systemctl start backup'`; check `~/neo-vm-test/files` and `…/enc` on
   the laptop.
5. **Alive refusal.** `neo restore ./build --vm devcopy --on local --original root@127.0.0.1:2222`
   must refuse. Then `just shutdown`.
6. **Restore, files.** `neo restore ./build --vm devcopy --on local --original
   root@127.0.0.1:2222 --disko zfs --forward 8443:443`. Expect the plan, one question, the
   restore log, `QEMU exited`, the second boot, the URL.
7. **Checks.**
   - `neo vm list` shows `devcopy installed running`.
   - `neo vm ssh devcopy -- systemctl is-active docker-swag docker-tinyauth` is active.
   - `curl -sk --resolve neo.<domain>:8443:127.0.0.1 https://neo.<domain>:8443/ -o /dev/null -w '%{http_code}'`
     gives 302.
   - `neo vm ssh devcopy -- cat /var/neo/appdata/vmtest/marker` prints the marker.
   - `neo vm ssh devcopy -- git -C /var/neo/config push` fails with the VM copy message;
     `git branch` shows `vm/devcopy`.
   - Negative control: `strings ~/…/nixos-disko/*.qcow2 | grep -c <marker>` on the dev VM's own
     (plain) image is at least 1.
   - `neo vm stop devcopy`, then `strings ~/.local/state/neo/vm/devcopy/disk.qcow2 | grep -c
     <marker>` is 0. Also grep for `BEGIN OPENSSH PRIVATE KEY`: 0.
   - `ls $XDG_RUNTIME_DIR/neo-vm/devcopy/` has no `disk.key` while the VM runs.
8. **Restart.** `neo vm start devcopy` (key from the age file), services come back. Then reboot
   the laptop: `neo vm list` shows `stopped`, `$XDG_RUNTIME_DIR/neo-vm` is empty,
   `neo vm start devcopy` works.
9. **Encrypted format and local folder.** `neo vm rm devcopy`, then the same restore with
   `--from-backup <user>@127.0.0.1:neo-vm-test/enc` (over the test sshd, from the client) and once
   with `--backup-dir ~/neo-vm-test/files`.
10. **Failure path.** Kill the restore after step 12 starts: no unit, no image, no key file
    remain; with `--keep-on-failure` the image and client key stay and `neo vm rm` clears them.

The dev build's `neo` input is `git+file:` on the laptop. `copy_inputs` copies it into the
installer, so the install works; a later `neo update` in the VM cannot fetch it. Set
`neo-cli.server.neoInput` to a GitHub ref in the test config, or accept the preflight warning.

## 15. Work split

Two agents, one interface. Neither touches the Phase 1 files
(`cli/src/commands/{status,logs,service}.rs`, `cli/src/utils/units/`, `cli/src/cluster/`). Both
read the cluster config only through the Phase 1 API (`Machine { ssh, repo, store, vm_host }`);
until it lands, `--on` and `--original` take logins and `--vm` needs a repo or backup flags.

**C1: VM runner, LUKS image, `neo vm` lifecycle.**

- `cli/src/commands/vm/mod.rs` (clap for `neo vm …` and the hidden `neo vm-host …`),
  `vm/host.rs` (host side: preflight, create, start, stop, rm, list), `vm/qemu.rs` (command lines
  for both modes, QMP client), `vm/image.rs` (`qemu-img` with LUKS), `vm/state.rs` (`vm.json`,
  paths), `vm/key.rs` (client age file), `vm/remote.rs` (`VmHost`: local or SSH, `nix copy` of
  neo and the runtime, the `-L` tunnel).
- `cli/src/main.rs` (the `Vm` and `VmHost` commands only), `cli/src/utils/locks/mod.rs`
  (`Scope::Vm`, the lock root).
- `nix/modules/cli/vm-runtime.nix` (package `neo-vm-runtime`), `nix/output/device/vm-installer.nix`
  (the netboot image with the fw_cfg key unit), `nix/modules/core/vm-host.nix` (`core.vmHost`).
- Tests: `qemu.rs` argv never contains the key; `vm.json` round trip; port choice skips used ports.

**C2: restore integration, VM profile, alive check.**

- `cli/src/commands/restore/vm.rs` (the flow of §5, steps 1–3, 5, 10–12, 16), `restore/vm_profile.rs`
  (the settings commit of §9 on `vm/<name>`), `restore/alive.rs` (§13).
- `cli/src/commands/restore/mod.rs` (new `RestoreArgs` fields, the `--vm` branch in `restore`),
  `restore/remote.rs` (classify the new flags; forward `--vm-copy`), `restore/local/mod.rs`
  (`--vm-copy` in `install_repo`: pushurl and hook).
- `nix/modules/core/vm-copy.nix` (`core.vmCopy`: qemuGuest, serial console; the banner text).
- Docs in the same commit: `docs/RESTORE.md` (a "Into a VM" section), `docs/CLI.md`,
  `agent/skills/neo-admin/references/cli.md`, this file's Status.
- Tests: `vm_profile` on sample settings (ZFS, ext4, Disko off, additional disks, Pi-hole);
  `alive` with a matching and a foreign key; the forwarded argv test with `--vm-copy`.

**Interface (owned by C1, used by C2):**

| Item | Shape |
|------|-------|
| `VmHost::open(spec: &str) -> Result<VmHost>` | `local`, a login or an alias |
| `VmHost::preflight(&self, &VmSpec) -> Result<HostFacts>` | free RAM, CPUs, disk, swap kind, port |
| `VmHost::create(&self, &VmSpec, &DiskKey) -> Result<Install>` | starts installer mode, holds the host lock |
| `Install::login(&self) -> Login` | `root@127.0.0.1:<local tunnel port>`, ephemeral |
| `Install::share_tag(&self) -> Option<&str>` | `neobackup` with `--backup-dir` |
| `Install::finish(self) -> Result<()>` | waits for QEMU to exit, starts disk mode, ends the hold |
| `Install::abort(self, keep: bool)` | the failure cleanup of §5 |
| `VmSpec` | name, machine, memory, cores, disk size, SSH port, forwards, backup dir, admin public key, original login |
| `DiskKey` | `new()`, `save(path, recipients)`, `load(path, identity)`; no `Debug` of the value |

C2 can start with a fake `VmHost` for its tests; C1 can test with `neo vm-host` alone and an
image restored by hand.

## 16. Open questions

1. **Hosts without Nix.** `nix copy` needs Nix on the host. Recommendation: require Nix (any
   install) and say so in the preflight; a static bundle (`nix bundle`) of QEMU is a later option.
2. **aarch64 hosts.** Only x86_64 is planned (OVMF, `qemu_kvm`). Recommendation: refuse other
   architectures in the preflight; add AAVMF when a real host needs it.
3. **GPU and other devices.** Neo core has no GPU setting; plugins pass `--device`. Recommendation:
   Phase 2 lists such containers as a warning; Phase 3 adds a core `core.hardware.devices` list
   that helpers read, so the VM profile can empty it generically.
4. **Static addresses beyond Pi-hole.** Only `pihole.localIP` is known. Recommendation: a
   `ui.machineAddress` hint on such options, so the VM profile finds them without names.
5. **`zfs` format from `--backup-dir`.** A ZFS destination on the host is a dataset, not a folder.
   Recommendation: the host runs `zfs send` into `ssh guest zfs recv` (a new remote command, no
   gate rule since no store is involved); out of scope until a host uses it.
6. **Config from a host folder without a repo.** The client reads it over its own SSH login, but
   `backup::Access` adds only the admin and backup keys. Recommendation: let `Access` use the
   login's ssh_config as is (no `IdentitiesOnly`) for this case.
7. **Memory locking.** `-overcommit mem-lock=on` keeps guest RAM out of swap but needs
   `LimitMEMLOCK` of the guest size, which user units do not get by default. Recommendation: warn
   about swap in Phase 2; `core.vmHost` can raise the limit for `homeserver` later.
8. **Image space on Neo hosts.** The state directory is on `/` with `/nix`. Recommendation: a
   `core.vmHost.stateDir` setting (a ZFS dataset with `com.sun:auto-snapshot=false`, outside
   `volumes.root`).
9. **Key copy for a second admin.** The client file is encrypted to all admin keys but lives on
   one laptop. A ciphertext copy next to the image would let any admin start the VM, but it puts
   (encrypted) key material on the host disk, against the decision. Recommendation: not now; the
   operator copies the `.key.age` file when needed.
10. **Fencing and failback** (§9, §13) are Phase 3 and need their own design.
