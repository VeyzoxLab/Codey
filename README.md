# Codey 0.4.2.1

[Tiếng Việt](README.vi.md) · [Architecture](docs/ARCHITECTURE.md) · [Sync](docs/SYNC.md) · [Contributing](CONTRIBUTING.md) · [Code signing policy](docs/CODE_SIGNING.md) · [Privacy](docs/PRIVACY.md)

Codey is a local-first Windows desktop workspace for AI conversations, coding agents and tasks. Turn a conversation into a task, attach a workspace, review proposed changes and undo edits from the same app.

![Codey workspace](docs/home.png)

## Getting started

The Windows x64 installer format is **MSIX**. Official targets Microsoft Store distribution. Local packages are unsigned by default. To run without installing, extract the portable ZIP and open **Codey.exe**. Install the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) if needed. See [Store packaging](docs/MSIX.md), [signature verification](docs/CODE_SIGNING.md) and [data removal](docs/PRIVACY.md#removing-codey).

Use `/todo Read docs tomorrow` and `/today` without a provider. For AI chat, connect a supported account or a local model in Settings. With an external provider, requests leave your device even when task sync is off.

Community starts with local storage and supports your own [Supabase project](docs/SYNC.md). Official includes a public project configuration. Sign-in and sync are optional.

## Projects

Choose **New project** in the sidebar, give it a name and optionally select a folder. **New project chat** starts a conversation with that project's folder and shared to-do list. **New chat** starts outside all projects with no folder. You can attach one explicitly or move the chat from **Conversation options**. Removing a project keeps its conversations and files, clears folder links and deletes its local tasks, project draft and schedules.

Project tasks stay local and separate from the personal Tasks board and Supabase sync. Use [the workspace guide](docs/WORKSPACES.md) for sandbox limitations, hooks and reproducible checks.

## Working with agents

Choose Chat for conversation, Plan for inspection or Agent for changes. Agents can use workspace tools, MCP connections (including elicitation, prompts and deferred tool discovery), Code Mode and subagents. Each turn can launch up to 24 subagents. Subagents cannot spawn others. Settings groups Models, Connections, Tools & Code Mode and Monitor into one place; the sidebar keeps daily actions only. Agents can apply multi-file patches with `apply_patch`, search respecting `.gitignore`, read nested `AGENTS.md` rules, create Git branches/commits, attach optional LSP diagnostics, manage GitHub/Linear issues and pull requests, and use Always-allow rules for local commands and paths.

Use **Create subagent** in the model menu or type `/subagent`. Name the agent and choose its model and permissions. Send the assignment in your next message. Agents can also create and invoke workers by ID during a turn, pin a separate account/model/effort per worker, link a project task for handoff, or run writable workers in an isolated Git worktree with the diff saved as an artifact.

Choose **Orchestrator** or `/orchestrator` to select a planning and review model and a separate executor for this conversation. Both receive chat context and attachments. They can use different providers and reasoning levels. In orchestration, both planner and executor stages may delegate up to 4 leaf helper subagents per stage (`create_subagent`, `invoke_subagent`, `parallel_subagents`); planner helpers stay read-only, helpers cannot spawn further agents, and all share the session budget and approval policy. Save defaults in Tools.

- **Ask** prompts for operations that require review.
- **Auto Review** allows routine operations including task creation and edits. Sensitive operations still prompt.
- **Turbo** skips review for enabled operations allowed by the mode, including shell commands and MCP. Commands requesting extra sandbox access still need approval. Use it only in trusted environments.

On Windows, PowerShell commands, verification, background commands and local MCP servers use AppContainer and a Job Object with networking off by default. An agent can request one-command outbound Internet access or read and execute permission for a specific external SDK folder. Shell commands have write access to the selected workspace. Local MCP servers receive no project folder grant. Browser, HTTP and provider tools have separate access. On macOS/Linux workspace shells use Seatbelt or bubblewrap when available (API keys go to Keychain/libsecret); otherwise they fall back to your user permissions. Shell edits to tracked Git files are recorded in undo history.

## Local vault

Open the **Vault** tab in the right panel or type `/vault` to store secrets per conversation or per project. Values are encrypted locally (DPAPI, Keychain or libsecret), write-only in the UI and never returned to the model, logs or backups. Agents only see variable names (`vault_list`) and can request environment injection for a command with `vault_inject` or the `vault` field on command/verify/background tools; every injection asks for approval and output is redacted with `[vault:NAME]`.

## Browser and skills

Open **Web** from the globe button or choose `/browse`. Each conversation gets a temporary browser session. With Edge or Chrome installed, you can click, type, drag, scroll and switch between desktop, phone and fit-to-panel views. Without a working browser executable, supported pages open as text. Use **Take control** to block further agent browser calls after the current action finishes. **Hand back** allows new calls. Closing the panel keeps the session alive. The power button ends it. Codey retains up to four sessions, evicting inactive sessions when needed.

Drag the left edge of the panel to resize it. Double-click the divider to reset. Expand for a larger view or use Escape to return.

Use `/skills` to browse local guides, including project skills from `.codey/skills/<id>/SKILL.md` or `.agents/skills`. Select a guide or prefix an Agent request with `/skill ui-review` and the URL to inspect. The model can also load a guide with `read_skill`. A guide cannot enable a disabled tool or override an approval.

## Development

Install Node.js 22.12 or newer, stable Rust with the MSVC toolchain, Visual Studio C++ Build Tools, the Windows SDK and WebView2. Run `npm ci` once in this folder. Use `npm.cmd` if PowerShell blocks npm scripts.

| Command | Community | Official |
| --- | --- | --- |
| Web development | `npm run dev` | `npm run dev:official` |
| Desktop | `npm run desktop` | `npm run desktop:official` |
| Compile check | `npm run check:community` | `npm run check:official` |
| Build executable | `npm run release` | `npm run release:official` |
| Build MSIX and archives | `npm run installer` | `npm run installer:official` |
| Web port | 4180 | 4181 |
| Development profile | `.codey-home/community` | `.codey-home/official` |
| Frontend | `dist` | `target/official/dist` |
| Windows binary | `target/release/codey.exe` | `target/official/release/codey.exe` |

Both variants use the same sources and dependencies. For Official only, copy `.env.example` to `.env.official` and supply an HTTPS project URL and a publishable key. Never use a server secret. The embedded values are visible to binary users.

Run the two development commands in separate terminals. Restart after UI changes to embed the new assets. The npm launchers isolate profiles and clear inherited Supabase overrides. For a custom Community project, use `.codey-home/community/.env`. Directly launched executables share the normal Codey data folder unless you set `CODEY_HOME` separately.

Packaging requires Windows x64, Windows PowerShell and the Windows SDK with MakeAppx. Official also requires Partner Center product identity in `installer/store.local.json` or `CODEY_STORE_IDENTITY`. See [MSIX setup](docs/MSIX.md). Run `npm run test:msix` after building Community to check the package and launch the unpacked binary with a temporary profile. Outputs stay under `release/<variant>/`. Nothing is submitted automatically.

## License

[GPL-3.0-only](LICENSE). See [third-party notices](docs/licenses/) and the [Lobe Icons license](public/logos/Lobe-Icons-LICENSE.txt).
