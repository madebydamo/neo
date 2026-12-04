# Images built with Nix (proposal)

Status: steps 1 and 2 done (2026-12-04): `nix/modules/core/images.nix`, check `nix-images`, the template example `templates/plugin/modules/services/example-nginx`. Plugins migrate per the table below. Origin: kanban cards #132 and #140.

## Problem

Plugins that build their own OCI image load it into Docker in three different
shapes and five forks of the same loader file. Each shape has a cost:

- **Loader unit** (`<name>-image`, oneshot with `RemainAfterExit`, the shape
  `docs/PLUGIN-DEVELOPMENT.md` still teaches). If a unit that `Requires=` it
  restarts between the switch's stop and its start, the loader runs the *old*
  generation's script, loads nothing and stays active. The new image is never
  copied, and the containers die with `No such image` (card #132, 19 s window
  on 2 December). A restart outside a switch never retries.
- **`preStart` loader** (`nix/_lib/load-image.nix` in the plugins). Correct, but
  the copy happens after the old container stopped. No cleanup of old tags.
- **`dockerTools` stream.** The whole tar is produced and read again at every
  load (docmost 96 s and 132 s, Biel crawler 160 s, unitree 39 s).

In every shape **the image is copied while the app is down**. An image change
costs 1–3 minutes of downtime, the kanban agent image 164 s.

Smaller problems: the weekly docker updater tries to pull Nix-built images
("pull access denied", six images on brugg every week); one image used under
three names is copied three times (TMR).

## Goals

1. One helper in Neo. A plugin declares its image once and uses its reference
   on the containers. No loader code in plugins.
2. **The new image is in Docker before the old container stops.** An image
   change costs a container restart, not a copy.
3. The load never depends on unit ordering, and every container start retries
   it (correct also without the switch step: boot, GC, rollback, plain
   `nixos-rebuild`).
4. Old tags are removed after the new container runs.
5. Nix-built images are known to the updater, the ledger and the GC.

Not a goal: zero downtime for the restart itself (see "Later").

## Design

### 1. Declaration: `neo.core.images.<name>`

```nix
# in a plugin module
let
  name = plugin.name "kanban";
in {
  neo.core.images.${name}.image = kanbanImage;   # nix2container image

  neo.services.${name} = ... // lib.neo.mkContainerDefinitions {
    ${name} = config.neo.core.images.${name}.ref;  # "<name>:<tag>"
  };

  virtualisation.oci-containers.containers.${name}.image = cfg.containers.${name};
}
```

Options (`nix/modules/core/images.nix`):

| Option | Type | Meaning |
|---|---|---|
| `image` | package | A `nix2container` image (has `copyTo`). Anything else is an eval error that names the nix2container builder. |
| `ref` | read-only str | `"<name>:<tag>"`. Tag = the image's content hash (`imageTag`). |
| `preload` | bool, default `true` | Load during the switch, before units stop (section 3). |

The attribute name is the Docker repository. Plugins use `plugin.name`, so
instances do not share a repository (the `neo-plugin-instances` check already
catches a missing prefix).

Several containers may use one `ref`. The image is then loaded once (TMR:
collector, pruner and reporter).

Only images that a container runs are built, loaded and preloaded. A plugin
declares its image outside `mkIf cfg.enabled`, because the default of
`containers.<c>` reads the `ref` also while the service is off.

The container option stays a normal string. If the operator overrides
`containers.<c>` with a registry image, the container no longer matches a
`ref` and Neo adds nothing to it.

### 2. Load in each container's `preStart` (the guarantee)

For every container whose `image` equals a declared `ref`, Neo adds to
`docker-<c>`:

- `preStart`: `neo-image-load <name> <tag>` from **the same generation** as
  the container. It takes `flock /run/neo/images/<name>.lock`, returns at once
  if `docker image inspect <ref>` succeeds, else copies with
  `copy-to docker-daemon:<name>:<tag>` (only the blobs Docker does not have).
- After a successful load or skip: remove the other tags of `<name>` that no
  container uses (`docker rmi` without `-f`; a tag still in use stays, the
  next start or the GC takes it). The tag of the last preload
  (`/run/neo/images/<name>.next`) is kept too, until a container of that tag
  starts (which deletes the file) and at most an hour: an old-generation
  container that restarts while a switch preloads must not delete the new
  image.
- `pull = "never"` on the container: Docker never asks a registry for it.
- `stopIfChanged = false`: a changed container is restarted after the
  activation, not stopped before it and started after it. It is down only for
  its own stop and start, not for the whole activation (the 19 s window of
  2 December).

A failed load fails `ExecStartPre`. `Restart=on-failure` (set by
oci-containers) retries, and the failed-unit view shows it. `TimeoutStartSec`
is already `0` in oci-containers, so a long copy is not killed.

No loader unit, no `Requires=`/`After=`. The #132 race cannot exist.

### 3. Preload in the switch, before anything stops (the uptime)

Neo adds `system.preSwitchChecks.neo-images`. NixOS runs these checks from
**the new system's** `switch-to-configuration`, before it installs the boot
loader and before it stops any unit (`do_pre_switch_check` in
switch-to-configuration-ng, verified on nixpkgs `1f607aa`). It sees every
switch path: `neo activate`, the system updater, generation rollback, plain
`nixos-rebuild switch`.

The script:

- Runs for the actions `switch` and `test`. For `boot` and `dry-activate` it
  does nothing (the preStart loads after the reboot).
- Loads every declared image with `preload = true` through the same
  `neo-image-load` (same lock, same skip). An unchanged image costs one
  `docker image inspect`.
- Loads at most 2 images at a time, each under `timeout 30m`.
- Does no cleanup: the old containers still run on the old tags. It writes
  `<name>.next`.
- **Never fails the switch.** A failed or timed-out load logs a warning and
  goes on; the container's preStart tries again (like `boot-install.sh`).
- Prints one line per image: `neo-images: kanban-agent loaded in 164 s (apps
  stay up)`.

Result: the old container runs while the copy happens. When the switch then
restarts `docker-<c>`, the preStart finds the tag and returns in well under a
second. The downtime of an image change is `docker stop` + `docker run` + the
app's own start.

`NIXOS_NO_CHECK=1` skips all pre-switch checks. Then the load falls back to
preStart: correct, only slower.

Disk: during a switch the old and the new tag both exist. With nix2container
only the changed blobs take extra space.

### 4. Updater, ledger, GC

- `docker-updater` leaves declared `ref`s out of the pull plan (no more "pull
  access denied"), but keeps them in `NEO_KEEP_REFS`.
- The ledger records them with `digest = null` (already supported: not
  pullable). Rollback by time to such a version works while the tag is still
  local; else the matching system generation brings it back.
- GC: unchanged. A Nix image whose container does not run is deleted, and
  preStart loads it again at the next start. A preloaded image for a switch
  cannot be collected mid-switch: GC and `neo activate` hold the system lock.

### 5. Checks

- Flake check `nix-images` (eval): every container with a Nix-hash tag
  (`<repo>:<32 chars>`, the rule `neo-plugin-instances` already uses) has a
  matching `neo.core.images` entry. First a **warning** (plugins migrate), an
  error from the next release on.
- Flake check `nix-images` also holds the eval tests (loader, `pull`,
  `stopIfChanged` on two containers that share an image, nothing on a
  container overridden with a registry image, the pre-switch check, the
  warning, a `dockerTools` image refused) and script tests with a fake
  `docker` (one load for two containers that start together, skip, cleanup
  rules, `.next`, preload never fails and skips `boot`).

### 6. VM test (2026-12-04)

A test plugin with one image (busybox httpd plus a 400 MB blob that changes
with each version) run by two containers, `imgtest-a` and `imgtest-b`. A probe
in the VM requested both every 0.2 s.

| Case | Result |
|---|---|
| First boot | One load (48 s) by `imgtest-b`, `imgtest-a` waited on the lock and skipped. One tag. |
| Switch A → B | Preload 12 s while both answered `A`. Then both restarted ("restarting", not "stopping"), preStart "already loaded", old tag A removed. **Down 3.7 s.** |
| Switch B → C, `NIXOS_NO_CHECK=1` | No preload: copy 9 s after the stop. **Down 11.6 s.** Starts still correct. |
| Old container restarted during the preload of D | Its preStart waited on the lock, kept D (`.next`). See the limit below. |
| `docker rmi` of the running tag (as the GC does), start | preStart loaded it again (9 s) once for both containers. |
| Docker updater | Plan has 14 images, none of them `imgtest`; `imgtest` is in the keep set. |

In both switches the stop took about 10 s because busybox httpd ignores
SIGTERM; a real app stops sooner.

The template example (`example-nginx`, nginx and the page in a 54 MB image,
`greeting` changed A → B → C → D): first load 6 s, each switch preloaded the
new image in 2 s while the old page answered, then the unit went from stop to
started in 0.8 s and one old tag was removed each time. Public `/health` 200,
`/` 302 to tinyauth.

### Known limit: a unit that restarts during the switch

switch-to-configuration lists the active units after the pre-switch check
(switch-to-configuration-ng `main.rs`, the `active` / `activating` test). A
unit that is stopping at that moment ("deactivating") is neither restarted nor
started by the switch. In the test, `imgtest-b` (restarted by hand during the
preload) kept running image C after the switch to D, until its next restart.

This is a NixOS race, not a new one, and it hits every unit. Here the result
is mild: the container runs the previous version, whose tag stays (it is in
use); nothing fails. A restart that waits on the image lock is "activating"
and is restarted by the switch; only a unit that is stopping at the moment of
the list is missed.

## Building the image

nix2container is the only builder: a change costs only its changed blobs
(kanban board 8.5 s vs. 96–160 s for a `dockerTools` stream). The helper does
not take `dockerTools` images.

Neo pins `nix2container` as a flake input and gives it to plugins through
`flakeModules.plugin` (a `perSystem` argument), so every plugin uses one
version and `templates/plugin` has it ready. Plugins drop their own
`nix2container` input. The loader uses the `copyTo` of the image, so the
skopeo that copies comes from Neo's pin too.

No Neo code uses `dockerTools` today, so this breaks nothing in Neo. Plugins
that still use a stream (docmost, Biel crawler, unitree) keep their own loader
until their migration step, which moves them to nix2container and the helper
together.

## Migration

| Step | Where | What |
|---|---|---|
| 1 | Neo | `nix2container` input and its `perSystem` argument in `flakeModules.plugin`; `nix/modules/core/images.nix`, `neo-image-load` (`.sh` + `writeShellApplication`), preSwitch check, updater plan, check as warning. |
| 2 | Neo docs | `docs/PLUGIN-DEVELOPMENT.md` "Image built by the plugin" (replace the loader unit), `docs/LIB.md`, `agent/skills/neo-plugin`, `templates/plugin` (`example-nginx`). Done. portrait itself migrates like the other plugins. |
| 3 | company_kanban | 3 images: board, agent, workbench. Delete the loader units, their `Requires=`, and drop them from `extraUnits`. |
| 4 | TMR | 5 units → declare once per image; collector, pruner, reporter share one `ref`. |
| 5 | simap, unitree, vbsg-viewer, docmost (×2), hermes sidecar (×2) | Same. docmost and unitree move from the stream to nix2container in the same step. |
| 6 | VBSG KPI, Biel crawler, VBSG_3DViewer, 3DViewer | Replace the `_lib/load-image.nix` forks with the helper. Biel to nix2container. |
| 7 | Neo | The check becomes an error. |

Per plugin: delete the loader unit and its file, declare the image, point the
container at `ref`. Bump the plugin's `neo` input to step 1 first.

Check on brugg and meilen after each plugin: `systemctl list-units --all
"*-image.service"` is empty for it, the switch log shows `neo-images: …`, and
`docker images <name>` shows one tag.

## Later (not in this plan)

The remaining gap is the restart itself. Closing it needs a second container
on the new image, a health check, and SWAG switched to it before the old one
stops. That only works for stateless apps (two writers on one database break
it), so it is a per-app opt-in, after this plan.
