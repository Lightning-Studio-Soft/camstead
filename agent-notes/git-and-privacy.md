# Git, worktrees and the privacy check
Read before committing or pushing, working in a git worktree, changing `tools/privacy_check.sh` or its hooks, or building the public history.

## The privacy check (rule 11)

Rule 11: no images of real homes in git; frames from real cameras go
in a gitignored `docs/qa/**/private/` folder.
`tools/privacy_check.sh` enforces rule 11 and more on every commit (pre-commit
hook: `git config core.hooksPath tools/hooks`; CI: `.github/workflows/privacy.yml`).
It refuses private paths (hub data, databases, keys, recordings, `private/`,
env files, Firebase configs), the camera password, anything in the local
gitignored `.privacy-denylist` (serials, public IP, MACs, emails), keys
(PEM, AWS access keys, Stripe `sk_`/`rk_` keys and `whsec_` webhook
secrets) and images outside `app/assets`, goldens, `docs/qa` and `docs/media` (the
README's demo-mode pictures and video, made by `docs/media/make_media.sh`). Run
`tools/privacy_check.sh --all` before any push, on its own, and push only
after it passes (`check && git push`, never `;` or a pipe). Never bypass
it with `--no-verify`.

## Traps: the privacy check

- **Don't pipe the privacy check before a push** (2026-10-12): in
  `privacy_check.sh --all | tail -1 && git push`, the pipeline's status is
  `tail`'s, so a failure still pushed. Run the check on its own, then push.
  `--all` also scans untracked files, so a worktree made inside the
  checkout must be in a gitignored folder (`.claude/worktrees/` is).
- **The privacy check refuses every `*/private/*` path**, templates
  included. Name template folders otherwise.
- **A worktree's privacy check had no denylist** (2026-10-17): `.privacy-denylist`
  is gitignored, so a worktree has none. The check falls back to the main
  checkout's denylist. The camera password is compared only where the
  camera's login file exists, so run `--all` there before a push.
- **The AWS account number is denylisted** (2026-10-25): a file with the
  site bucket's full name (`camstead-site-<account>`) is refused ("contains
  a private value", not shown). Docs write `<account>`, or a command that
  finds it: `$(aws sts get-caller-identity --query Account --output text)`.
- **So is dev's execute-api address** (2026-10-27). Write "dev's ApiUrl" or
  `make outputs ENV=dev`.

## Traps: worktrees

- **Never share a `CARGO_TARGET_DIR` between two checkouts** (a worktree of
  another commit). Workspace crates get the same build hashes, so the other
  tree's artifacts look fresh and the build fails on types that exist in
  the source. `cargo clean -p <each workspace crate>` fixes it. This
  includes the main checkout's `hub/target`: two branches built into it at
  once (2026-12-04) got each other's `camstead-core`, with
  `Detection::Sound` errors in a tree without it. Give each worktree its
  own, e.g. `hub/target-<branch>`, and delete it with the worktree.
- **A worktree has none of the gitignored files** (`cloud/private/`,
  `app/android/app/google-services.json`, the hub library in
  `app/packages/camstead_hub_native/native/`). A QA helper started there
  died at once without the FCM service account, and pushes failed
  (2026-10-12). Point `FCM_SERVICE_ACCOUNT_FILE` at the main checkout's file
  (`doorbell_qa.sh` takes it), copy `google-services.json`, and build the
  hub library from the worktree's own source.
- **A worktree made for an agent may start at the last pushed commit**, not
  at local `main`. With unpushed work on `main`, run `git merge --ff-only
  main` in it first and check `git log -1`.

## Traps: layout changes

- **A layout change that turns a folder into a symlink deletes its ignored
  files** on `git pull` (2026-10-12, the reverted split: `hub/` became a
  symlink, and `hub/.data` holds the local hub's identity and pairings).
  Before pulling such a change, move the folder aside (`mv hub
  hub.pre-split`) and carry its ignored files over.

## The public history (ADR 0026)

`tools/publish_history.sh` builds a public history from a private one
(authors rewritten to `PUBLIC_AUTHOR`, every commit checked) for a new
public repository.

The licence (ADR 0105): MPL-2.0 (the root `LICENSE`) for the hub, the app
and the rest, AGPL-3.0-only for `cloud/` (`cloud/LICENSE`), and Apache-2.0
`LICENSE` files in `hub/crates/camstead-driver-sdk`,
`hub/crates/camstead-driver-types`, `hub/crates/camstead-driver-kit`,
`hub/drivers/sample-python` and `contracts/`; `NOTICE` and the README's
"Licence" say which. The script copies the history as it is and doesn't
write or check licence text, so commits before 2026-10-25 still carry the
Apache-2.0 `LICENSE`, and those from ADR 0104 to ADR 0105 (2026-10-25) an
AGPL-3.0 one for everything (ADR 0104 and 0105, "Consequences"). There is
no CLA: pull requests need a DCO sign-off instead.

| Goal | Command |
|---|---|
| The public history, locally (nothing pushed; ADR 0026) | `nix develop .#rust -c tools/publish_history.sh <empty folder>` (`STRIP_SESSION_LINKS=1`, `CAM_ENV`, … in its header) |

## Commit authorship

A maintainer's commits, their agents' included, are authored, committed and
signed off (`Signed-off-by`) as that maintainer's own GitHub user, through
its `<id>+<login>@users.noreply.github.com` address: the commit links to the
account and no private email enters the history. Never as the LLC or a
shared address, and no co-author lines. Agents pass the identity per command
(`git -c user.name=… -c user.email=… commit`): the repository's shared
config is the maintainer's. A squash merge takes the same address
(`gh pr merge --author-email`), or GitHub uses the account's own commit
email. Contributors sign off as themselves (`CONTRIBUTING.md`).

## Pull requests

`main` takes changes only as squashed pull requests (AGENTS.md rule 12). The
`main-protection` ruleset refuses pushes, admins' too (they bypass only
through a pull request), allows only squash, and wants `ci`, `privacy` and
`dco` to pass, on the pull request and, once the ruleset has its
`merge_queue` rule, in the merge queue, which runs the same folders' jobs
with the hub on Linux, macOS and Windows (cloud-and-release.md "CI and
the merge queue"). No approving review is required: only people with
write access can merge or queue, so a maintainer reviews an outside
contributor's pull request before queueing it. The squashed commit takes
the pull request's title and
description (repository settings, `tools/setup_github_repo.sh`).

1. Branch from the latest `origin/main`: `git fetch origin && git switch -c
   <type>/<topic> origin/main`.
2. Commit as the person you work for ("Commit authorship"), signed off,
   never `[skip ci]`: a skipped check never reports, and the pull request
   waits for it forever.
3. `tools/privacy_check.sh --all && git push -u origin <branch>` (a
   contributor's `origin` is the fork).
4. `gh pr create -R Lightning-Studio-Soft/camstead --base main --title
   '<type>(<scope>): …' --body-file <file>`. The body follows the template
   ("Pull request descriptions"). It becomes the commit's message: end it
   with the author's `Signed-off-by:` line, and link no chat or agent
   session.
5. A change anyone can see: `tools/pr_screenshots.sh <n> --goldens` adds
   each golden the branch changed, before and after, and demo-mode captures
   given as arguments ("Screenshots for visible changes" in `qa.md`).
6. Merge only with the go-ahead of the person you work for, once the checks
   pass: `gh pr merge <n> --squash` adds it to the merge queue, which
   merges it once its checks pass there too. Never `--admin`: that merges
   past the queue, and the push to main then runs the queue's checks only
   after the fact. In the queue GitHub writes the squash itself, with the
   account's own commit email (`--author-email` applies to a direct merge
   only). Then bring the local branch to `origin/main`.

The `pr-assets` branch holds those pictures, with no history of its own;
never merge it.

## Pull request descriptions

Every pull request's description has the template's sections
(`.github/PULL_REQUEST_TEMPLATE.md`), in plain words, for a reader who
hasn't seen the code:

- **Summary:** one or two lines on what changes and for whom, with the
  issue it closes.
- **Problem:** what was wrong or missing, as a person using Camstead saw
  it, and its cause once known (a log line, a file and line).
- **Fix:** what changed and why this way: the main parts, not every file.
- **Reproduction steps:** a bug's numbered steps, what happened and what
  should have; then what the same steps do now. A feature: how to try it.
  Name the setup (phone or emulator, at home or away, the camera, demo
  mode).
- **How you tested it:** the commands, with each `make check` summary line,
  and the template's checklist ticked or struck through.
- **Screenshots:** before and after for a change anyone can see
  (`tools/pr_screenshots.sh`), or "None" and why.

Write the body from scratch rather than leaving the template's HTML
comments in it (they'd land in the squashed commit), except the two
screenshot markers. A section that doesn't apply says so in a line, never
vanishes. Update the description when the change does: it is the commit
message.

## Traps: filter-repo (the public history)

- **filter-repo's `--paths-from-file` renames don't select** (2026-10-12):
  a `src==>dst` line only renames, so a history filtered with renames alone
  keeps nothing of `src`. Write the plain `src` line first (directives
  apply in order).
- **filter-repo removes the clone's `origin`**: a script that then runs
  `git remote remove origin` gets exit 2, which `set -e` turns into a
  silent stop.

## Licences by folder (ADR 0105)

MPL-2.0 for `hub/`, `app/`, `tools/`, `site/` and the rest (root
`LICENSE`); AGPL-3.0-only for `cloud/` (`cloud/LICENSE`); Apache-2.0, each
with its own `LICENSE`, so drivers can use any licence, for
`hub/crates/camstead-driver-sdk`, `hub/crates/camstead-driver-types`,
`hub/crates/camstead-driver-kit`, `hub/drivers/sample-python`,
`contracts/` and `docs/drivers.md`'s protocol text. Never move cloud code
into the hub or the app, nor MPL code into the Apache folders, nor make
those depend on a hub crate (`camstead-driver-kit/tests/licences.rs`
fails). No CLA: contributions come under their folder's licence with a
DCO sign-off. Code ported from MIT or Apache-2.0 projects (reolink_aio)
keeps attribution in `NOTICE` and a header comment. Never copy GPL or
AGPL code (neolink): it can't go into the MPL-2.0 hub and app.
`make deny` in `hub/` and `cloud/` (`deny.toml`, run by CI) fails on a
dependency whose licence isn't on that workspace's list: no GPL, LGPL or AGPL
in the hub; the cloud takes AGPL-3.0, MPL-2.0 and permissive ones.
