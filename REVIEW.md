# Reviewing pull requests

Every pull request is reviewed against this page. Its author merges it once a maintainer has
approved it and its checks are green.

## Who reviews

- Someone who didn't write the PR. Often that's an agent run by a maintainer.
- Anyone can comment, but only a maintainer approves. The approval names the commit it covers.
- An approval covers that commit, plus later commits that only merge `main` in (see below). Any
  other push needs a new review before merge.
- The author answers each finding with a fix or a reason, then asks for a re-review.

## When the author may merge

Both of these, checked right before merging:

1. A maintainer approved the PR's current head commit, or every commit after the approved one only
   merges `main` in (see below).
2. **All checks** is green on the current head commit, and the PR has no conflict with `main`.

`main` may have moved since the checks ran. That's fine: they don't run again for it, because every
push to `main` runs everything. When `main` turns red, fixing it comes before the next merge.

Squash merge. Delete the branch after.

### Merging `main` in after approval

An approval stays valid when the only commits after it merge `main` into the branch, so the author
doesn't need a fresh review for that. Before merging, the author checks both of these:

- The PR's own changes are the same: `git diff <approved> <head> -- <the PR's files>` is empty, and
  `git diff --stat origin/main...<head>` lists the same files as at approval.
- Any merge conflict was only in `Cargo.lock`, and **All checks** is green on the new head (all
  builds use `--locked`).

If a conflict touched any other file, or anything in the PR's own files changed, ask for a new
review.

## What every PR must pass

1. **Checks pass**: **All checks** is green, as described under [Checks](#checks). No test ignored
   or deleted, and no check loosened, to get there.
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

- Read the issue, the PR description and the whole diff, and see that the [checks](#checks) are
  green on the head commit. They don't need to be run a second time.
- Findings are concrete: file and line, what's wrong, what would fix it. Mark nice-to-haves as
  "optional"; only the rest block the merge.
- Don't push to, fix or merge someone else's PR.

## Checks

GitHub runs them ([ci.yml](.github/workflows/ci.yml)) on the PR's head commit merged with `main`,
in jobs side by side. **All checks** is green only when every one of them passed, and that is the
full run: fmt, the app icon, the build, every test, the examples, `rune check` and the headless
snapshots.

- A PR that changes only guides, licences, issue forms or packaging scripts runs no Rust.
  Everything else, a file the workflow doesn't know included, runs all of it.
- Every push to `main` runs everything. A release is made from a commit where that run is green
  (see [RELEASING.md](RELEASING.md)).
- If GitHub can't run them, run the commands in
  [AGENTS.md](AGENTS.md#before-you-hand-work-back) on the head merged with `main`, and give the
  results with the approval.
