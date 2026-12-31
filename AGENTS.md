# Working on mindmirror

mindmirror is a Rust workspace built on Rune (https://github.com/anomalyco/rune), a pre-release
GPU-rendered UI framework. Every check you need runs headless on Linux; you never need a display.

## Before you hand work back

Run what your change can affect and keep all of these green. CI (`.github/workflows/ci.yml`) runs the
same steps on every pull request.

```sh
cargo fmt --all --check
scripts/make-icon.py --check
cargo build --workspace --locked
cargo test --workspace --locked
cargo check --workspace --examples --locked
rune check
scripts/snapshot.sh out
```

Then look at the PNGs in `out/` yourself. `scripts/snapshot.sh` renders with the CPU painter
(`RUNE_CPU_FIRST=only`) and fails when a render no longer matches its reference in `snapshots/`
(more than 16 pixels off by more than 16 in a channel), or has none. If you changed what the
window shows on purpose, copy the new renders over the references and say which in the PR, and
update the key list in `scripts/snapshot.sh`. `SNAPSHOT_COMPARE=0` skips the pixel check, for a
machine whose renders you don't trust. The script renders as many scenes at a time as the machine
has processors; `SNAPSHOT_JOBS=2` renders two at a time, for a machine you share.

The app lists the licences of all it ships with in `crates/mm-app/assets/Licences.txt`. A test fails
when that no longer matches `Cargo.lock`, the logos or the fonts. Write it again with:

```sh
MM_WRITE_LICENCES=1 cargo test -p mm-app licences
```

The app icon is drawn by `scripts/make-icon.py`. To change it, change the script, run it, and commit
the PNGs it writes in `assets/icon/mindmirror.iconset`.

## Pull requests

Every PR is reviewed against [REVIEW.md](REVIEW.md) by someone who didn't write it. Merge your own PR
only when a maintainer has approved your head commit and **All checks** is green on it. Put a "Not
verified" list in the description for anything you couldn't check here.

## Checking UI headless

Debug builds of `mm-app` take Rune's agent flags:

```sh
target/debug/mm-app --list-scenes
target/debug/mm-app --scene light --settle --scale 2 --snap out/x.png
target/debug/mm-app --scene dark --settle --tree out/x.json      # elements, rects, a11y tree
target/debug/mm-app --script s.json --frames 24 --every 3 --strip out/strip.png
```

Give every element you will test or script a `.key(...)`; the tree shows keys as paths like
`window/page/placeholder`. For unit tests, drive `rune::Runtime` directly (see the tests in
`crates/mm-app/src/main_tests.rs`). Rune's own docs: `crates/rune/README.md` (Agent tooling section) and
`examples/hello` in the Rune repo.

## Timing an ask

`MINDMIRROR_TIMING=1` makes `mm-app` print, to stderr, how long each step of every ask takes
from ⌘Return: reaching the agent link, starting the agent, opening its session, sending the
prompt, the first text in the answer and the end. To time a real agent's own start and sessions
outside the app: `cargo run -p mm-acp --example acp_timing -- npx -y <adapter>`. The app starts the
default agent when the window opens and keeps one session open ahead of the next new question
(`Asks::warm`), and loads the open note's earlier session before its first ask of the run
(`State::warm_resume`). An agent other than the default starts when the agent window opens for it
(`Asks::warm_named`). The end-to-end test `timing_of_asks` (ignored) compares that with `WARM=0`.

## Where things go

- `crates/mm-app`: the app. Window, editor, note list, and wiring the other crates
  together. Keep protocol and storage logic out of it.
  Slash commands are in `src/commands.rs`, and the built-in ones with their prompts in
  `src/commands/builtin.rs`: name tools, components and Canvas functions there in backticks, so
  the test that checks they exist sees them.
  Write what the window says as a Mac reads it ("Settings (⌘,)") and pass it through
  `desktop::words`, which gives it a PC's keys on Linux. Headless renders and tests show the Mac's
  window on any computer; `desktop::show_linux` (the `linux*` scenes) shows the Linux one.
- `crates/mm-acp`: ACP client (agent-client-protocol 5.9, ACP protocol v1). Starts the agent
  over stdio, opens sessions, sends prompts, streams updates. No UI code.
- `crates/mm-ui`: turns A2UI v1.0 (a subset) into rune-kit elements, for the
  inline, margin and whole-note slots, and turns user actions back into events. Enforce the limits
  (200 components, depth 12, 256 KB, 4 surfaces per note). Also draws mindmirror's `Canvas`
  (an agent's SVG, through Rune's sandboxed SVG renderer).
- `crates/mm-sandbox`: runs the JavaScript a `Canvas` carries, in QuickJS with no file, network,
  timer or module APIs, under memory, stack, time and size limits. No Rune, no UI.
- `crates/mm-store`: notes as `.md` files in a folder, an assets folder beside each note, and
  ask/answer history as JSONL beside the notes.
- `crates/mm-mcp`: mindmirror's own stdio MCP server, passed to the agent in ACP `session/new`.
  Tools: `ui_show`, `ui_remove`, `note_read`, `note_propose_edit`.
- `crates/mm-settings`: the settings file (agents, the default one, remembered permissions, the
  notes folder) and finding an agent's program. No UI or process code. Its format is in
  `crates/mm-settings/README.md`.
- `crates/mm-icloud`: iCloud Drive for the notes: whether this Mac is signed in with iCloud Drive
  on, where iCloud Drive keeps the notes (`iCloud Drive/mindmirror`), opening System Settings to
  sign in, and asking macOS to download notes still only in iCloud. No UI, no mindmirror crates.
- `crates/mm-update`: updating the app: the release's facts and download (with macOS's own `curl`),
  every check of a new app (`src/genuine.rs`), and the swap (`src/place.rs`). Its docs say what it
  trusts: only the Developer ID signature and Apple's notarization, never the address. No setting,
  file or environment variable may change where updates come from, and nothing an agent can call may
  start one. No UI, no mindmirror crates; when to look, to say so and to restart is in mm-app's
  `src/updates.rs`.
- `crates/mm-fake-agent`: a scriptable ACP agent for the end-to-end tests
  (`crates/mm-app/src/e2e_tests/`), which start the whole app against it as a real process. A
  test tool, never shipped; no other crate depends on it. The end-to-end tests run the built
  `mm-fake-agent` and `mm-app` binaries, so run `cargo build --workspace` before `cargo test`
  (CI does), or they test a stale agent.

## Rune

- Rune is pinned in the root `Cargo.toml` (`[workspace.dependencies]`) to one revision of its
  `dev` branch. `.rune-pin.json` records the same revision for `rune check`. Rune needs no
  `[patch.crates-io]` entries.
- To bump: `rune pins sync --rev <new dev rev>`, update `RUNE_REV` in `.github/workflows/ci.yml`
  and the `channel` in `rust-toolchain.toml` to match Rune's, copy the notices of the new Rust's own
  library into `crates/mm-app/assets/licences/rust-std.txt` (from its `rust-src` component), then
  run every check above.
- Rune moves fast. When an API differs from what you expect, read the pinned source in
  `~/.cargo/git/checkouts/rune-*/6069225*/` rather than guessing.

## Rules

- `unsafe_code` is forbidden workspace-wide.
- Keep each crate to its job above; add a dependency between crates only in the direction
  `mm-app -> everything`, `mm-ui -> mm-sandbox`, `mm-mcp -> mm-ui, mm-sandbox`. The others depend
  on no other mindmirror crate.
- Notes are the user's files. Never rewrite a note without going through an undoable edit.
