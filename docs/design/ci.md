# CI, commit messages and release branches

State on 2026-12-28: the PR checks, the commit rule, the `stable` workflow and channel setting, the
disko boot test, and the nightly `dev` VM smoke test run in GitHub Actions. PR AI review and PR
autofix live in [autofix.neo](https://github.com/heimcloud/autofix.neo) on the operator's own
homeserver.

## Branches

| Branch | Role | How it changes |
|---|---|---|
| `dev` | Unstable. For tests on real servers. | Direct push or PR, plus automatic rebase onto `master` whenever `master` advances (`.github/workflows/sync-dev.yml`, `tools/ci/sync-dev.sh`). `dev` may carry additional commits ahead of `master`, never vice versa |
| `master` | Latest. The default branch and the target of every PR. | Rebase merge of a PR, or a push of commits that passed the checks on `dev` |
| `stable` | `master` as it was 7 days ago, plus backports. | Only the nightly job (`.github/workflows/stable.yml`) and backports |

`master` stays the default branch. A server whose `neoInput` names no branch
(`github:madebydamo/neo`) follows the default branch, so another default would move those servers.
GitHub shows "Compare & pull request" after a push to `dev`. It is only a hint and has no setting.
When `master` receives new commits, `.github/workflows/sync-dev.yml` runs `tools/ci/sync-dev.sh`
(tested by flake check `sync-dev-script`, `tools/ci/sync-dev.test.sh`) to fast-forward or rebase
`dev` onto `master` and pushes with `--force-with-lease` via `STABLE_DEPLOY_KEY` (which also starts
`check.yml` on the updated `dev`). On a rebase conflict, `dev` is left untouched and the job opens
or updates `dev: rebase conflict with master`, closing it on the next clean sync.

## Checks

`.github/workflows/check.yml` runs for every pull request and for every push to `dev` and `master`.

| Job | What it checks |
|---|---|
| `commits` | Commit messages, no merge commits, no local files (`settings.toml`, `secrets.yaml`, `build/`), gitleaks on the new commits |
| `lint` | alejandra, `cargo fmt`, links and anchors in the docs (lychee, offline), actionlint |
| `evaluate` | `nix flake check --no-build`: every flake output evaluates (`tools/ci/checks.sh evaluate`) |
| `rust` | `cli-clippy` and `cli-tests` (`tools/ci/checks.sh rust`) |
| `build` | Every other flake check, in three parallel parts (`tools/ci/checks.sh 1/3`, `2/3`, `3/3`) |
| `ok` | Passes only when all the others passed. The one check to require for `master` |

- A new flake check needs no change in the workflow: `checks.sh` reads the names from the flake.
- `--no-build` makes Nix read-only: it does not write source copies to the store, and an expression
  that reads such a copy fails on an empty store (`hermes-agent` does this). `checks.sh evaluate`
  evaluates the checks once before, which writes the copies.
- For a pull request, the jobs test the merge result with the target branch. `commits` looks only at
  the commits of the pull request.
- gitleaks reads only the new commits. Old commits contain the public key pair of the dev VM and test
  data, which it reports.
- The same checks run locally: `just check` and `just check-commits`.

### Runners

The jobs run on GitHub's standard runners, which are free for public repositories, together with
GitHub's 10 GB Actions cache. A pull request can contain any code, so the workflow has a read-only
token and no secrets, and it must never run on a self-hosted runner in a home network. Do not change
the trigger to `pull_request_target`: it gives the code of a stranger a token that can write.

`evaluate`, `rust` and `build` cache `/nix/store` through `nix-community/cache-nix-action` on
GitHub's built-in cache (no external service, no secrets, automatic LRU eviction). `rust` uses a
two-level key so changes under `cli/src/` still restore the compiled Rust dependencies
(`neo-unwrapped-deps`), and commits that do not touch `cli/` reuse `cli-clippy` and `cli-tests`.

A repository setting decides which contributors need an approval before their first run
(Settings → Actions → General).

## Commit messages

```text
<area>: <what changes>

Why, and what the reader must know. Optional.
```

- `<area>` is the service, module or part that changes: `immich`, `web`, `cli`, `nix`, `docs`,
  `hermes`. More than one: `nextcloud,searxng: …`.
- The area replaces the change type. Do not write `feat:`, `fix:` or `hermes/fix:`.
- The first line has 100 characters or less, no emoji and no full stop at the end. Details go into the
  body, after an empty line.
- No trailers or notes from AI tools. Human co-authors are welcome.
- One change per commit. `master` accepts only rebase merges, so every commit of a pull request lands
  there with its own message. Merge commits and `fixup!` commits do not pass.

`tools/ci/commits.sh` is the only place with these rules. CI, `just check-commits` and the
`commit-msg` hook in `.githooks` call it; flake check `commit-rule` tests it
(`tools/ci/commits.test.sh`). The hook accepts `fixup!` commits and merges, because those exist only
until the rebase.

## `stable`

Every night `.github/workflows/stable.yml` runs `tools/ci/stable.sh` (tested by flake check
`stable-script`, `tools/ci/stable.test.sh`) and calculates:

```text
target = the newest state of master that is 7 days old and passed the checks
stable = target + the backports that target does not contain yet
```

- **Age is the push time, not the commit date.** Commits can wait on a local branch for weeks before
  they reach `master`. GitHub's activity list (`repos/…/activity?ref=refs/heads/master`) has the push
  times.
- **Backport:** `git cherry-pick -x` onto `stable`. The line "cherry picked from commit …" tells the
  job when `target` contains the original, and the backport is dropped.
- **Fixes overtake:** a bug can reach `stable` on day 7 while its fix is only a few days old. A commit
  whose body has `Fixes: <hash>` is backported at once if `stable` contains `<hash>`, and together
  with it if not.
- **Hold:** repository variable `STABLE_HOLD=true` stops the job while a problem in `master` is open.
- The job rebuilds the branch only when `target` or the backport list changed, then runs `lint`,
  `evaluate`, `rust` and `build` (1/3–3/3) on the candidate bundle before force-pushing `stable`.
  Each published state gets an immutable tag `stable-<date>` (`-2`, `-3`, … on same-day reruns),
  which keeps the revisions in server lock files reachable and gives a rollback target.
- The job pushes with a deploy key (secret `STABLE_DEPLOY_KEY`), not with the workflow token. The
  `Stable` ruleset blocks deletions, force pushes and updates of the branch, and on a personal
  repository its bypass list accepts deploy keys but not GitHub Actions.
- If a backport conflicts, `stable` stays as it is, the job fails and opens or updates a GitHub issue
  (`stable: backport conflict`), and closes it on the next clean publish.

`stable` delays only Neo. Servers lock nixpkgs themselves, and container images follow the
docker-updater. Operators choose the stream in `services.system-updater.channel` (`master`, `stable`,
`dev`; mapped to `github:madebydamo/neo[/<branch>]` in `templates/homeserver/modules/inputs.nix` and
`cli/src/utils/profile.rs` whenever `neo-cli.server.neoInput` is not set to a custom repo/ref).
Settings migrations only go forward, so `cli/src/utils/channel.rs` (called from `apply_edit` and
`neo settings patch`) checks GitHub's compare API against `flake.lock` and refuses a switch to
`stable` until `stable` contains the server's current revision.

## PR AI review and autofix (`autofix.neo`)

Pull requests come from forks, where GitHub Actions cannot push and cannot use a server's local
Hermes setup. [autofix.neo](https://github.com/heimcloud/autofix.neo) runs on a homeserver under its
own GitHub account (`heimcloud`) and handles both advisory PR review and PR autofix for an explicit
allowlist of trusted PR authors (`services.autofix.autofix.prAssist.trustedAuthors`, pinned by
GitHub login and numeric user ID; empty list runs on nothing).

Untrusted pull requests are never cloned or executed. For trusted authors:

1. **Isolated sandbox with full dev tools:** the worker clones the PR branch into a fresh scratch
   workspace and runs local Hermes inside a `bubblewrap` (`bwrap`) sandbox with read-only host
   paths, no access to `/var/neo`, `/etc/neo`, or GitHub tokens, an ephemeral `HERMES_HOME`, and the
   full Neo dev toolchain (`alejandra`, `cargo`, `rustc`, `clippy`, `rustfmt`, `nodejs`, `just`,
   `shellcheck`, `actionlint`, `lychee`, `nix`).
2. **AI review:** Hermes inspects the PR against [AGENTS.md](../../AGENTS.md) and can run checks in
   the sandbox. The outer worker redacts the output and posts or updates one sticky advisory comment
   (`<!-- neo-ai-review -->`). It never merges or blocks. A `no-ai-review` label turns it off.
3. **PR autofix:** when CI checks fail on the PR's current commit, Hermes fixes formatting, commit
   messages (`tools/ci/commits.sh`), or failing tests and verifies the fix in the sandbox. The outer
   worker checks the redaction gate and pushes with `--force-with-lease` (requiring write access to
   this repository and "Allow edits from maintainers" on the PR), or comments with the fix when push
   is not allowed. It stops after `maxAttempts` (default 2), and a `no-autofix` label turns it off.

A push with the bot's account starts GitHub Actions checks again; a push with the workflow token
would not.

## More checks

| When | Workflow | What it runs |
|---|---|---|
| Changes in `nix/modules/disko/` or `nix/modules/core/base.nix` | `.github/workflows/disko-boot.yml` | `nix run .#disko-boot-test` using `/dev/kvm` on `ubuntu-24.04` |
| Every night on `dev` (02:00 UTC) | `.github/workflows/vm-smoke.yml` | `tools/ci/vm-smoke.sh`: boots the QEMU VM with `swag`, `tinyauth` and `dufs`, checks units, internal reachability, public health 200, UI 302 to tinyauth, no SWAG `emerg`, and Docker network isolation |

## Order

1. PR checks and the commit rule (done)
2. `stable` with the nightly job and channel setting (done)
3. VM tests (`disko-boot.yml`, `vm-smoke.yml`) (done)
4. PR AI review and PR autofix in `heimcloud/autofix.neo` (in progress)
