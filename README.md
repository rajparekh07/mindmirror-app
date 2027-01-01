# mindmirror

A minimal notes editor with agents built in. You type in a clean page, ask an agent about a line
with Cmd+Return, and the answer (text or a small UI the agent builds) takes its place. Agents
connect over ACP (Agent Client Protocol); the UI they build is a subset of A2UI, drawn with Rune.

Shift+Cmd+Return opens a small window to ask from anywhere in the app.

mindmirror runs on Macs with Apple silicon, and on [Linux](#linux) (x86_64) as a beta. Its checks run on
Linux without a display.

## Build and run

```sh
cargo run -p mm-app            # opens the window on ~/mindmirror ($MINDMIRROR_NOTES to pick another folder)
scripts/snapshot.sh            # renders every scene headless into out/ and checks it
cargo test --workspace
rune check                     # Rune pins + cargo check
```

The end-to-end tests run the built programs, so run `cargo build --workspace` before
`cargo test --workspace`.

The toolchain comes from `rust-toolchain.toml` (it matches the pinned Rune revision). The `rune`
CLI is installed from the same revision:

```sh
cargo install --git https://github.com/anomalyco/rune --rev 60692252b953373ac66b1322550544fcb3999d4f --locked rune-cli
```

## Install on your Mac

Download `mindmirror.dmg` from the
[latest release](https://github.com/rajparekhinc/mindmirror-app/releases/latest), open it and drag
mindmirror into Applications. [The web page](https://rajparekhinc.com/mindmirror/) has the same
download. You need a Mac with Apple silicon (M1 or later) and macOS 13 or later. The download is
signed and notarized. Intel Macs aren't built yet.

Notes go in `~/mindmirror`. The first launch puts one there: a short setup guide
(`crates/mm-app/src/guide.md`) to follow and then delete. It never comes back.

On a Mac, mindmirror updates itself. It looks for a newer version when it opens and once a day, and says so in
a line under the notes list. Update downloads it, checks it, and starts mindmirror again on the same
note, once no agent is answering and everything you typed is saved. It installs only a newer
mindmirror that's signed with the same Developer ID and notarized by Apple. **Check for Updates…** in
the mindmirror menu looks at once, and Settings (⌘,) > Updates turns the looking off. To look, it asks
GitHub for the newest release; it sends nothing about you or your notes. mindmirror has to be in your
Applications folder. A build you make yourself doesn't update itself. Version 0.0.1 can't
either: download the new one once.

To build the app on your Mac: `scripts/bundle-mac.sh` (needs the `rune` CLI above; output goes to
`dist/`). A build you make this way isn't signed with a Developer ID. Every push to `main` also
runs the **Mac app** workflow, which makes the same kind of unsigned build and keeps it for 14 days.
[RELEASING.md](RELEASING.md) is how maintainers make the signed download.

## Linux

The Linux version is a beta. Nobody has tried it on a real desktop yet. It has only run on computers
without a screen: installed on Ubuntu 20.04, 22.04 and 24.04, and opened on Fedora, Arch and openSUSE
with another system's libraries. A real graphics card, a touchpad, typing that needs an input method
(Hindi, Chinese, Japanese) and an agent that's signed in are all untried. If something doesn't work,
please [open an issue](https://github.com/rajparekhinc/mindmirror-app/issues) and say which
distribution and desktop you use.

Take one of these from the
[latest release](https://github.com/rajparekhinc/mindmirror-app/releases/latest):

- **Ubuntu, Debian, Mint, Pop!_OS**: `mindmirror-linux-x86_64.deb`. Open it to install it, or run
  `sudo apt install ./mindmirror-linux-x86_64.deb`.
- **Fedora, Arch, openSUSE and the rest**: `mindmirror-linux-x86_64.tar.gz`. Unpack it and run
  `./install.sh` in it, which adds mindmirror to your apps menu, for you only. `README.txt` in it
  lists the packages it needs.

You need a 64-bit Intel or AMD computer and a distribution with glibc 2.31 or later (most since 2020:
Ubuntu 20.04, Debian 11, Fedora 32). It works in Wayland and X11 sessions. What a Mac has in its menu bar
(Settings, Licences, zoom, Quit) is in the menu button at the top right, and Ctrl stands in for ⌘.
iCloud sync is only on a Mac, and so is updating from inside the app: on Linux, install the new
download over the old one.

To build both files yourself, run `scripts/release-linux.sh`. It needs Docker, and leaves them in
`dist/`. Install what you built the same way as the downloads.

## Agents

Claude Code is set up on first launch. Settings (mindmirror > Settings…, or ⌘,) lists your agents
and the ones you can add. Adding one checks that it starts and says what to do if it doesn't. Once
added, it can be the default or be asked with `@` on a line.

**Test**, on an agent's page and where you add one, asks it for a one-word answer and shows a green
check with how long that took, or what went wrong. It runs only when you press it, because the
answer uses a little of your plan with the agent. The agent gets none of your notes and none of
mindmirror's tools, works in an empty folder, and is refused everything it asks permission for.

| Agent | What mindmirror runs | Before the first ask |
| --- | --- | --- |
| Claude Code | `npx -y @agentclientprotocol/claude-agent-acp@…` | Node.js. Run `claude` once to sign in. |
| Codex | `npx -y @agentclientprotocol/codex-acp@…` | Node.js. Sign in from Settings or the answer's button (ChatGPT), or set `CODEX_API_KEY` in its Environment. |
| Agy (Google's Antigravity CLI) | `agy acp` | Install the Antigravity CLI and run `agy` once to sign in with Google. |
| Grok Build (xAI) | `npx -y @xai-official/grok@… agent stdio` | Node.js. Run `npx @xai-official/grok` once to sign in with your xAI account. |

The `npx` agents are pinned to one version of their package; npx still fetches that package's
own dependencies the first time it runs.

In a note, each agent shows as its logo. Rest the pointer on it for the name.

Any other ACP agent works too, including one you wrote: choose Custom Agent and type the line you'd
use to start it in Terminal, such as `my-agent --acp`. Test it there, or add it without. For an
agent people know, its name is enough: mindmirror fills in the rest of the start command. Agents
people know, such as Gemini CLI or GitHub Copilot, show their own logo. Any other shows an emoji,
which you can pick there or later on the agent's page. What you put in an agent's Environment, keys
included, is saved unencrypted in mindmirror's settings file, which only your user account can read.

When an agent says you need to sign in and offers a sign-in it runs itself, its page in Settings and
the answer show a button for it.

The agents' logos belong to their owners and aren't covered by the MIT licence: see
[`crates/mm-app/assets/logos`](crates/mm-app/assets/logos/README.md).

## Slash commands

Type `/` at the start of a line or after a space to pick a command. It sends the default agent a
ready-made prompt, and the answer lands under the line. Return runs the highlighted command. One is
highlighted once you've typed two letters of its name, or picked it with the arrow keys; until then
Return is a new line, so `/opt` stays text. Inside a sentence `/plan` may be just a word, so there
Tab runs it.

- `/canvas a map of the three days`: words after the name go with it. Tab completes the name.
- `Sales were 3, 5 and 8 /chart`, then Tab: the command works on the line it ends.
- `/summary` on an empty line: it works on the whole note. A command that needs more to go on
  asks for it.
- A command that rewrites the whole note (`/shorten` or `/tidy` on an empty line) shows you the
  change first, also with Full access. **Allow once** makes all of it, and one ⌘Z takes it back.
  Adding lines isn't a rewrite. An agent that writes the note's file with tools of its own goes by
  its access, as always.
- For text you've selected, right-click and pick **Commands**.
- `/custom` makes a command of your own, and changes or deletes one. `{input}` in its prompt is
  where the words after the command go.

The built-in ones are listed in `crates/mm-app/src/commands/builtin.rs`, with what each one sends.

## Sync with iCloud

Settings (⌘,) > iCloud > Sync with iCloud copies your notes, with their images and history, into
iCloud Drive (`iCloud Drive/mindmirror`) and uses that folder from then on. macOS uploads every
save and brings in what your other Macs save; mindmirror looks for new notes every 15 seconds,
and Sync Now looks at once. The folder the notes were in before stays as it was. On another Mac,
press the same button: its notes join the ones already there, a note that's already there isn't
copied twice, and nothing in iCloud Drive is overwritten (a different note with a taken name
comes in as "Title 2").

It needs this Mac signed in to an Apple Account with iCloud Drive on. When it isn't, the iCloud
section says so and opens System Settings, since no app can sign you in itself. Nothing else is
needed: no iCloud entitlement or Apple Developer setting.

Two Macs editing the same note at the same moment works like any other change made outside
mindmirror: your typing is kept in a "(conflicted copy)" note, never lost. Notes deleted or
changed on another Mac follow too, unless you're typing in them.

If the notes folder can't be opened (signed out of iCloud, the folder still downloading, a disk
error), what you type is kept in `unsaved/` beside the settings file, so neither quitting nor a
crash loses it, and saved into the notes folder as soon as one opens. The same goes for a note
whose file can't be written (a full disk, a read-only folder): the sidebar says so and where the
text is, and mindmirror keeps trying. If it had to be closed first, the text goes back into that
note the next time it opens, or into a new one beside it if the note was changed meanwhile.

Only notes move: Recently Deleted and any other files stay in the old folder. Choosing another
folder later (Choose… or Use Default) doesn't copy the notes back out of iCloud Drive.

## Layout

| Crate | Job |
| --- | --- |
| `crates/mm-app` | The app: window, editor, note list, and the wiring between the other crates. |
| `crates/mm-acp` | ACP client: start an agent over stdio, sessions, prompts, streamed updates. |
| `crates/mm-ui` | Renders agent-built UI (A2UI subset) with rune-kit in the inline, margin and whole-note slots. |
| `crates/mm-store` | Notes as Markdown files, an assets folder per note, history as JSONL. |
| `crates/mm-mcp` | mindmirror's own stdio MCP server handed to the agent (`ui_show`, `note_read`, ...). |
| `crates/mm-sandbox` | Runs the JavaScript of an agent's `Canvas` in QuickJS, with no file or network access and strict limits. |
| `crates/mm-settings` | The settings file: agents, permissions, the notes folder. Also finds an agent's program. |
| `crates/mm-icloud` | iCloud Drive for the notes: is this Mac signed in, where the notes go, System Settings. |
| `crates/mm-update` | Looks for a newer mindmirror, checks that it's genuine and puts it in the app's place. |
| `crates/mm-fake-agent` | A scripted ACP agent for the end-to-end tests. Not shipped. |

`snapshots/` holds a reference picture of every scene `mm-app --list-scenes` prints: the window in
each of its states, light and dark. [AGENTS.md](AGENTS.md) says more about each crate, the checks to
run and the rules to keep, for people and for agents.

## Crash log

If mindmirror closes by itself, `~/Library/Logs/mindmirror/crashes.log` says where in the code it
happened: one line with the time, the version and the place. The error's own text is left out, since
it can quote a note. The file stays on your computer and under 16 KB.

## History

Each note's agent activity is kept in `.mindmirror/history/NOTE_ID.jsonl` and shown with
Cmd+Y. It records asks, answers, tool calls, permission answers, Keep, Discard and the cards an
agent showed. For a card it keeps only which card and which button was pressed, never what was
typed into it. The agent's own answer after a press is kept as answer text, so if an agent
repeats a typed value back, that value ends up in the history.

Rune: https://github.com/anomalyco/rune, pinned to dev at `60692252b953373ac66b1322550544fcb3999d4f`.

## Contributing

Feel free to open issues and feature requests. Pull requests are for approved contributors:
[CONTRIBUTING.md](CONTRIBUTING.md) says how to become one.

## Licence

[MIT](LICENSE). The licences of everything else in the app are in
[`Licences.txt`](crates/mm-app/assets/Licences.txt), which the app opens from its menu.
