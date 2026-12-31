# mm-settings: the settings file

mindmirror keeps its settings in one JSON file. The settings page (⌘,) edits it, and you can
edit it by hand too.

## Where it is

| | Path |
| --- | --- |
| `$MINDMIRROR_SETTINGS` set | that path |
| `$MINDMIRROR_CONFIG` set | `settings.json` in that folder |
| macOS | `~/Library/Application Support/mindmirror/settings.json` |
| Linux and others | `$XDG_CONFIG_HOME/mindmirror/settings.json`, else `~/.config/mindmirror/settings.json` |

The file is written the first time the settings page closes, the setup guide's prompt is copied or
mindmirror quits, and after each change. Headless
runs (snapshots, CI) without `$MINDMIRROR_SETTINGS` keep settings in memory and never read or
write it.

Beside it, `unsaved/` keeps notes typed while no notes folder could be opened, or whose file
couldn't be written, one JSON file each, until they're saved into the notes folder
(`mm_store::Unsaved`).

## What's in it

```json
{
  "version": 1,
  "notes_folder": "/Users/me/Notes",
  "default_agent": "claude-code",
  "agents": [
    {
      "id": "claude-code",
      "name": "Claude Code",
      "command": "npx",
      "args": ["-y", "@agentclientprotocol/claude-agent-acp@0.119.2"],
      "model": "opus",
      "effort": "high",
      "offered": {
        "models": [{ "id": "default", "name": "Default" }, { "id": "opus", "name": "Opus" }],
        "efforts": [{ "id": "low", "name": "Low" }, { "id": "high", "name": "High" }]
      }
    },
    {
      "id": "gemini-cli",
      "name": "Gemini CLI",
      "command": "gemini",
      "args": ["--experimental-acp"],
      "env": { "DEBUG": "1" }
    }
  ],
  "commands": [
    { "name": "standup", "prompt": "Write my standup from this note: yesterday, today, blockers." },
    { "name": "recipe", "prompt": "A weeknight recipe for {input}, with a shopping list." }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `version` | File format version. This one is `1`. |
| `notes_folder` | The notes folder, a full path. Left out (or relative): `~/mindmirror`. `$MINDMIRROR_NOTES` beats it for one launch. |
| `default_agent` | The `id` of the agent ⌘Return asks. Left out or unknown: the first agent. |
| `agents[].id` | Stable id. Renaming an agent keeps it. |
| `agents[].name` | Shown on answers and in settings. |
| `agents[].command` | The program that starts the agent: a name looked up on `PATH`, or a full path. A leading `~/` is your home folder. |
| `agents[].args` | Arguments, one word each. A leading `~/` is your home folder; nothing else is expanded: no `$VAR` or `*`. |
| `agents[].env` | Variables added to the agent's environment. |
| `agents[].model` | The model the agent answers with, by the agent's own id for it. Left out: the agent's own default. |
| `agents[].effort` | How hard the model thinks (its reasoning effort), by the agent's own id for it. Left out: the agent's own default. |
| `agents[].access` | `"supervised"`: every request the agent makes waits on a permission card. Left out (or `"full"`): Full access, the default. |
| `agents[].offered` | The models and efforts the agent offered the last time it opened a session, so the settings page can list them before it runs again. mindmirror writes it; editing it changes nothing the agent does. |
| `commands[].name` | One of your own slash commands: what follows the `/`. Lower-case letters of any alphabet, digits, `-` and `_`, at most 24. |
| `commands[].prompt` | What the agent is sent. `{input}` stands for the words typed after the command, else for the line, the selection or the note it runs on. |
| `look_for_updates` | `false`: mindmirror doesn't look for a newer version by itself. Left out: it does, when it opens and once a day. |

`commands` is written by `/custom` in a note. mindmirror refuses a new command with a built-in
one's name; one already here (made before mindmirror had a built-in of that name, or written by
hand) wins over the built-in. An entry with a name mindmirror can't type, or with no prompt, stays
in the file and in `/custom`'s list but not in the menu.

`model` and `effort` are set from the settings page or the agent window's picker. They work for
any agent that offers them over ACP as session settings (`configOptions` with the categories
`model` and `thought_level`), as Claude Code, Codex and Grok Build do. mindmirror sets them on
each session before its turn, and only to a value the agent offers; one it doesn't offer (an
older model, say) is left to the agent.

`access` is set from the settings page or the agent window, as in T3 Code's two modes. With Full
access, mindmirror allows the agent's permission requests itself, with no card. These still get
a card: requests that touch mindmirror's own settings and rules, the `.mindmirror` folder,
version control, an agent's own configuration (`.claude`, `.agents`, `.codex`) or the agents'
instruction files (`AGENTS.md`, `CLAUDE.md`), writes to a folder that holds one of those (the
notes folder or the home folder as a whole), commands that name any of those, a request for
more access itself (Codex's additional sandbox permissions), and a request the agent offers no
allow-once for. The command check is plain text matching: it doesn't see a path a command
builds itself, and `git push` or `git reset` that name no `.git` go ahead. Supervised gives
every request a card. A value this version doesn't know reads as Supervised.

Going from Supervised to Full access is the user's own choice, made in the app. mindmirror keeps
the ids of the agents on Supervised in `permissions.json` too, and when this file says Full access
(or nothing) for one of them, at launch or while the app is open, the agent stays Supervised, the
file is put right and the window says so. An agent that's new in the file starts with what it
says, Full access when it says nothing, as one added on the settings page does.

Either way, an agent that offers a mode setting (`configOptions` category `mode`) is moved out of
a mode where it decides by itself before each turn. For Claude Code those are `bypassPermissions`,
`acceptEdits` and `auto`, and the agent goes to `default`. For Codex they are `agent-full-access`,
`agent` and `workspace-write`, and it goes to `read-only`. In a mode that doesn't ask, the agent
never sends its requests, so mindmirror couldn't keep asking about its own files. If the agent
stays in such a mode, the turn doesn't run. Gemini CLI's `yolo` and `autoEdit` count as modes
that don't ask, and so does any mode mindmirror doesn't know, when the agent offers `default` or
`read-only`: it's switched, and if it won't switch, the turn doesn't run. `plan` is left alone.
An agent that offers its modes only the older ACP way (`modes` and `session/set_mode`) is
switched the same way. Modes that ask are known by id only, never by what the agent calls them.
If an agent offers modes but none that mindmirror knows asks first, its window says that
mindmirror can't keep it away from its own settings, and that Supervised can't be promised for
it: such an agent's turns still run, in whatever mode it is in.

What an agent may always do is not in this file. The permission cards keep it in
`permissions.json` in the same folder, keyed by the agent's `id` (see `crates/mm-app/src/ask/permissions.rs`).
The answer block's ✓ menu adds two more there: Always Keep Answers
(`"keep_answers": true`: a finished answer goes into the note without a press of Keep, as one
undoable edit) and Edit Notes Without Asking (the same `edit_in` rule a card's Always allow
records for the notes folder). The settings page lists those rules for each agent and takes
them back with Forget, and removing an agent forgets its rules, so a later agent given the same
id doesn't inherit them. Whatever the rules say, an agent's edits never reach this folder (`settings.json`, `permissions.json`)
or `.mindmirror/` in the notes folder without a card, nor version control's folders there
(`.git/`, any folder whose name ends in `.git`, any folder that holds `HEAD`, `objects/` and
`refs/`, and `.hg/`, `.jj/`, `.svn/`, `.bzr/`, `_darcs/`, `.pijul/`, `.husky/`, `.githooks/`, at any
depth: a hook written there runs as code outside any sandbox; a notes folder that is or sits in
one gets no Always for edits), and Always allow for edits is never
offered for a notes folder that is `/`, a volume root, the home folder or a parent of it, or
that holds this folder.

## Ready-made agents

`src/presets.rs` lists the agents settings can add with one button: Claude Code (`claude-code`),
Codex (`codex`), Agy, Google's Antigravity CLI (`agy`), and Grok Build (`grok-build`). Each is an
ordinary entry once added, so it can be edited like any other. The `npx` ones pin their package's
version; when an app update pins a newer one, an entry still on an older pin of the same package,
with nothing else changed, moves to it when the file is read.

## How the agent is found

`command` is looked up on, in order (relative folders on a `PATH`, and relative commands,
are never used): mindmirror's own `PATH`, then `/opt/homebrew/bin`,
`/usr/local/bin`, `~/.local/bin`, `~/.npm-global/bin`, `~/.volta/bin`, `~/.bun/bin` and nvm's
Node versions (newest first), then the `PATH` your login shell sets up (`$SHELL -ilc`, read once,
only when the first places don't have it; it gives up after 5 seconds and never waits on
processes a startup file leaves running). An app opened from the Finder gets only the system
folders on its `PATH`, so without this `npx` wouldn't be found. An agent whose `env` sets `PATH`
is looked up on that alone. When the program isn't found, the answer block says so and what to do.

## Safety

- Fields this version doesn't know are kept and written back as they were, at every level.
- A file that can't be read is never overwritten: the defaults are used, and the file is renamed
  to `settings.json.unreadable-<ms>` before the next save.
- A change made outside mindmirror while it's open is picked up within about a second of using the
  window, except while the settings page is open.
- If a setting changed in mindmirror at the same time, the outside file is kept as `settings.json.outside-<ms>`
  before mindmirror saves over it.
- A file with a newer `version` is used as far as this version understands it and never saved
  over.
- Saves write a temp file and rename it, so a crash never leaves half a file.
