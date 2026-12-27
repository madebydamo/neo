# CI, commit messages and release branches

State on 2026-12-27: the PR checks and the commit rule exist. The `stable` branch, the repair bot, the
VM tests and the AI review are planned.

## Branches

| Branch | Role | How it changes |
|---|---|---|
| `dev` | Unstable. For tests on real servers. | Direct push, no PR |
| `master` | Latest. The default branch and the target of every PR. | Rebase merge of a PR, or a push of commits that passed the checks on `dev` |
| `stable` (planned) | `master` as it was 7 days ago, plus backports. | Only the nightly job and backports |

`master` stays the default branch. A server whose `neoInput` names no branch
(`github:madebydamo/neo`) follows the default branch, so another default would move those servers.
GitHub shows "Compare & pull request" after a push to `dev`. It is only a hint and has no setting.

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

## `stable` (planned)

Every night a job calculates:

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
- **Hold:** a switch stops the job while a problem in `master` is open.
- The job rebuilds the branch, so it force-pushes. Each state gets a tag `stable-<date>`, which keeps
  the revisions in the lock files of servers reachable and gives a target for a rollback.
- The result must pass the same checks before the push. If a backport conflicts, `stable` stays as it
  is and the job reports it.

`stable` delays only Neo. Servers lock nixpkgs themselves, and container images follow the
docker-updater. Settings migrations only go forward, so a server may change to `stable` only when
`stable` contains the revision it runs. The setting for the channel must check that.

## Repair bot (planned)

Pull requests come from forks, where the workflow token cannot push. A bot on a homeserver with its
own GitHub account repairs them. It needs write access to this repository and "Allow edits from
maintainers" on the pull request. Without that it writes a comment with the fix.

The bot reads the pull request and never runs its code.

1. **Formatting:** it formats the files of each commit with its own alejandra and rustfmt, and puts the
   change into the commit that caused it.
2. **Commit messages:** a model gets the diff and the old message and returns only text. It has no
   tools and no token, because the text of a pull request can contain instructions. The new message
   must pass `tools/ci/commits.sh`, and the files of the commit must stay identical.
3. It keeps the authors, pushes with `--force-with-lease`, and comments what it changed and how to
   update a local branch.
4. It stops after two attempts, and a `no-autofix` label turns it off.

A push with the bot's account starts the checks again; a push with the workflow token would not.
[autofix.neo](https://github.com/heimcloud/autofix.neo) already polls pull requests and uses Hermes, so
it is the base.

## More checks (planned)

| When | Check |
|---|---|
| Changes in `nix/modules/disko/` or the boot loader | `just test-disko-boot`, needs KVM on the runner |
| Every night on `dev` | The VM smoke test from [AGENTS.md](../../AGENTS.md) |
| Every pull request | AI review against `AGENTS.md`: comments only, never blocks |

## Order

1. PR checks and the commit rule
2. `stable` with the nightly job
3. Repair bot
4. VM tests and AI review
