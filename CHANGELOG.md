# Changelog

## Unreleased

- Add `git_branch` and `git_commit` tools, worktree isolation for writable subagents (diff saved as an artifact), and undo-journal checkpoints for files changed by shell commands.
- Support MCP 2026-07-28 Multi Round-Trip Requests (`input_required`/`inputRequests`/`inputResponses`/`requestState`) with an interactive input dialog, `prompts/get`, deferred tool discovery for large MCP catalogs, and a refresh/reconnect action.
- Allow per-subagent account/model/effort, link project tasks for handoff, and surface subagent results on the shared task board.
- Use macOS Keychain or Linux `secret-tool` for API keys on non-Windows platforms, and wrap workspace shells in bubblewrap (Linux) or Seatbelt (macOS) when available.
- Improve token accounting (Unicode-aware, images/tool schemas), retry HTTP 429 with `Retry-After`, add fallback account/model, per-chat and per-project cumulative budgets, configurable auto-fix attempts, and Vite vendor chunk splitting.
- Add GitHub/Linear write actions (create pull request, comment, update issue) that always require approval, plus persisted Always-allow rules for local commands and file paths managed in Settings.
- Show daily/per-chat usage and estimated-call counts in Monitor, and round-trip the new agent settings in JSON backups.

## 0.4.2.1

- Bump the application release version to `0.4.2.1` (`VERSION` file); Windows file version and MSIX package version `1.4.2.1`, while Cargo keeps the SemVer base `0.4.2`.
- Discover nested `AGENTS.md` / `CODEY.md` / `.codey/rules.md` by folder (bounded depth/count/size) and add path-scoped `read_rules`.
- Respect nested `.gitignore` rules in `search_files` / `list_files`, with `include_ignored` override.
- Add `apply_patch` for multi-file Add/Update/Delete patches with pre-validation, undo history and rollback on partial failure.
- Add optional LSP diagnostics after edits (`lspEnabled`, `lspServers`, `lspTimeoutMs`) with reusable stdio sessions.
- Support MCP OAuth 2.1 PKCE (metadata discovery, dynamic registration, token refresh) and MCP resources list/read tools.
- Redesign Settings with grouped sticky sections, embedded Models/Connections/Tools/Monitor views, LSP controls and a decluttered main sidebar/header.

- Auto-compact long agent and subagent turns near the model context window, keep the original goal and recent turns, save dropped transcripts as artifacts and emit `context_compacted` events.
- Run independent local read-only tool calls concurrently in Auto Review and Turbo modes.
- Discover project skills from `.codey/skills/<id>/SKILL.md` and `.agents/skills` alongside built-in workflows.
- Add Anthropic prompt-caching breakpoints for the system prompt and stable tool catalog.
- Give `verify_changes` a 180-second default timeout (`verifyTimeoutSecs`) and tighten sensitive-path and risky-command classification to avoid substring false positives.

- Replace WiX MSI packaging with Windows SDK MSIX packages and separate Community and Partner Center identities.

- Group chats in local projects with one task board and an optional folder per project.
- Recover interrupted provider streams with bounded retries and a 90-second idle timeout.
- Run Windows shell and stdio MCP processes in AppContainer jobs and support a local PreToolUse veto.

- Separate Community and Official build paths, development profiles and web ports.
- Include Harness V2 in UI checks and keep legacy approval limits for existing profiles.
- Package reviewed documentation images and isolate archives by variant.
- Add contributor guidance and Windows checks.
