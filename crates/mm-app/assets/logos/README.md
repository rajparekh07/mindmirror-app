# Agents' logos

The marks of agents people know, shown in notes and in Settings so the agents can be told apart.
They are trademarks of their owners and are **not** covered by mindmirror's MIT licence. mindmirror
isn't made or endorsed by any of these companies.

| File | Shown for | Owner | Copied from |
| --- | --- | --- | --- |
| `claude.svg` | Claude Code | Anthropic | [T3 Code](https://github.com/pingdotgg/t3code) `94365f1`, `apps/web/src/components/logoPaths.ts` |
| `openai.svg` | Codex | OpenAI | the same file |
| `antigravity.png` | Agy | Google | T3 Code `94365f1`, `apps/web/src/components/Icons.tsx` |
| `grok.svg` | Grok Build | xAI | the [ACP registry](https://github.com/agentclientprotocol/registry) `2715036`, `grok-build/icon.svg` |
| `gemini.svg` | Gemini CLI | Google | [LobeHub Icons](https://github.com/lobehub/lobe-icons) `c71762f`, `packages/static-svg/icons/gemini-color.svg` |
| `copilot.svg` | GitHub Copilot | GitHub | the same folder, `githubcopilot.svg` |
| `opencode.svg` | OpenCode | Anomaly | the same folder, `opencode.svg` |
| `goose.svg` | Goose | Block | the same folder, `goose.svg` |
| `cursor.svg` | Cursor | Anysphere | the same folder, `cursor.svg` |
| `qwen.svg` | Qwen Code | Alibaba | the same folder, `qwen-color.svg` |
| `kimi.svg` | Kimi | Moonshot AI | the same folder, `kimi-color.svg` |
| `mistral.svg` | Mistral Vibe | Mistral AI | the same folder, `mistral-color.svg` |
| `cline.svg` | Cline | Cline Bot | the same folder, `cline.svg` |
| `junie.svg` | Junie | JetBrains | the same folder, `junie-color.svg` |
| `openhands.svg` | OpenHands | All Hands AI | the same folder, `openhands-color.svg` |
| `kiro.svg` | Kiro | Amazon | the same folder, `kiro-color.svg` |

T3 Code and LobeHub Icons are MIT licensed (`LICENSE-t3code`, `LICENSE-lobe-icons`) and the ACP
registry is under the Apache License 2.0 (`LICENSE-acp-registry`). Those licences cover the files,
not the marks.

Show a logo as it is: don't redraw it, recolour it or add effects. What a file draws in
`currentColor` is a one-colour mark, black on light and white on dark. To add a logo or take one
out, change its file, its line here and its entry in `src/logos.rs`. A logo from a new place also
needs that place's licence here and a line in `LOGOS` in `src/licences_tests.rs`. An agent without
one shows an emoji.
