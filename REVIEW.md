# Reviewing pull requests

Every pull request is reviewed against this page. Its author merges it once the reviewer has
approved it and the checks pass.

## Who reviews

- A reviewer who didn't write the PR. Often that's an agent run by a maintainer.
- A maintainer's agents write and review from the maintainer's own GitHub account, and GitHub won't
  let an account approve its own PR. So the verdict is the first line of a review comment, whoever
  reviews:
  - `Review: approved at <head sha>`
  - `Review: changes requested at <head sha>`, followed by numbered findings.
- Anyone can comment here, so a verdict counts only from a maintainer or an approved contributor.
- An approval covers that commit, plus later commits that only merge `main` in (see below). Any
  other push needs a new review before merge.
- The author answers each finding with a fix or a reason, then asks for a re-review.

## When the author may merge

All of these, checked right before merging:

1. The newest review verdict is `approved`.
2. Either that verdict names the PR's current head commit, or every commit after the approved one
   only merges `main` in (see below).
3. The checks passed on the current head commit merged with the current `main`, and the verdict
   (or a later reviewer comment) names that commit and lists the commands and results.

Squash merge. Delete the branch after.

### Merging `main` in after approval

An approval stays valid when the only commits after it merge `main` into the branch, so the author
doesn't need a fresh review for that. Before merging, the author checks both of these and says so
in a PR comment that names the approved and current commits:

- The PR's own changes are the same: `git diff <approved> <head> -- <the PR's files>` is empty, and
  `git diff --stat origin/main...<head>` lists the same files as at approval.
- Any merge conflict was only in `Cargo.lock`, and the checks passed on the new head (all builds
  use `--locked`).

If a conflict touched any other file, or anything in the PR's own files changed, ask for a new
review.

## What every PR must pass

1. **Checks pass**: fmt, app icon, build, tests, examples, `rune check`, headless snapshots, as
   listed under [Checks](#checks). No step skipped, no test ignored or deleted to get there.
2. **Scope matches its issue**: the PR touches only its own crate or folder, plus `Cargo.lock`
   (and the workspace `members` list in `Cargo.toml` when it adds a crate). Changes anywhere else
   are called out in the description with a reason.
3. **Tests cover the new behaviour**, including the failure cases: bad input, missing files,
   an agent that dies or sends garbage, limits being hit.
4. **No `unwrap`, `expect` or `panic!` on user or agent input paths**. Anything read from disk,
   the agent, the network or the keyboard returns an error instead. Tests may unwrap.
5. **No secrets**: no tokens, keys, personal paths or credentials in code, tests or fixtures.
6. **Dependencies are justified**: each new crate is named in the description with why it's
   needed. Prefer what the workspace already uses. Crate dependencies follow the directions in
   [AGENTS.md](AGENTS.md).
7. **Rune stays in `mm-app` and `mm-ui`**. No other crate depends on Rune or rune-kit.
8. **UI changes come with a headless PNG** (`mm-app --snap`) in the PR, and updated references in
   `snapshots/` when the default window changed.
9. **Unverified parts are listed**: anything the author couldn't check (it needs a Mac, a
   signed-in agent, a real IME) is listed in the description under "Not verified".
10. **Notes stay safe**: nothing rewrites or deletes a user's note except through an undoable edit.

## How the reviewer works

- Read the issue, the PR description and the whole diff, then run the [checks](#checks).
- Findings are concrete: file and line, what's wrong, what would fix it. Mark nice-to-haves as
  "optional"; only the rest block the merge.
- Don't push to, fix or merge someone else's PR.

## Checks

The reviewer runs the same steps as `.github/workflows/ci.yml`, on the PR's head commit merged with
the current `main` (for a stacked PR, with its current base), and puts the commands and results in
the verdict comment that names the commit. If GitHub Actions can't start, that run is enough.

```sh
git checkout --detach <head> && git merge --no-edit origin/main   # or the PR's base branch
export CARGO_PROFILE_DEV_DEBUG=line-tables-only                     # as ci.yml sets
cargo fmt --all --check
scripts/make-icon.py --check
cargo build --workspace --locked
cargo test --workspace --locked
cargo check --workspace --examples --locked
rune check            # rune CLI at RUNE_REV from ci.yml; if it can't be installed, say so
scripts/snapshot.sh out
```

`scripts/snapshot.sh` reads `target/debug/mm-app`, so run it without a custom `CARGO_TARGET_DIR`
or point it at that build. If `main` moves before the author merges and the merge into the branch
has conflicts outside `Cargo.lock`, the checks run again.
