# Changelog

## Unreleased

- Allow Orchestrator planner and executor stages to delegate up to 4 leaf helper subagents per stage (`create_subagent`, `invoke_subagent`, `parallel_subagents`); planner helpers stay read-only, helpers cannot spawn further agents, and all share the session budget and approval policy.
- Lazy-load chat history: SQLite maintains `thread_headers` and triggers, `load` accepts `summary: true` for metadata-only startup, full conversations open via `thread_get`, content search runs through `thread_search`, the UI pages messages in groups of 60, and backups/archive/bulk actions hydrate unopened chats first.
- Type the UI RPC request/result map and discriminated stream events, return every daily usage bucket for `usage_stats` with stale-response guards, and add local per-provider/model pricing overrides (`settings.modelPricing`) applied to future calls in Monitor.
- `apply_patch` rollback now undoes each earlier edit transactionally, keeps an audit trail with `undone_at`, reports conflicting path/change IDs, and keeps restoring independent files after a conflict.
- Harden Windows CI and sandbox startup: both workflows fetch the advertised ref using the repository object format and verify `GITHUB_SHA`, AppContainer tests stage an accessible Node runtime, and AppContainer shells get `PSModulePath` restricted to inbox Windows PowerShell modules.
- Add a local write-only vault for threads and projects (`vault_list`, `vault_inject`, and optional `vault` environment injection for command/verify/background tools). Values are encrypted with OS protection (DPAPI/Keychain/libsecret), never returned to the UI or model, always require approval, and are redacted from shell output, background logs, artifacts, tool audit logs and events.
- Add a read-only `git_log` tool (hash/date/author/subject with optional path and limit); `git_commit` now stages only paths visible to workspace tools, worktree isolation skips protected files, and internal Git commands suppress repository hooks/signing config.
- Harden credentials and boundaries: preserve the `key` field on non-credential records such as memories, release old OS keychain entries on secret rotation/deletion, reject destination changes before sending a stored credential during `connect`, and parse real URL hosts for browser localhost access.
- Fix agent reliability: deferred `mcp_call_*` tools require approval, budget extensions stop at the tool-call/round ceiling, local `/today`/`/todo` and Code Mode scripts bypass cumulative spend limits, linked task/subagent state always finishes, subagent tool/verify/citation events stay out of the parent reply, MCP elicitation dialogs clear on timeout, context compaction never reports token growth, GitHub/Linear write actions are blocked in Plan mode, subagent launch slots are refunded on failure, and UI-initiated resume ignores the disabled `invoke_subagent` toggle.
- Fix provider/MCP/job handling: retried streams no longer duplicate a replayed prefix or lose resumed text in replay arrays, empty/absent Chat tool arguments parse as `{}`, MCP discovery skips `tools/list` when the capability is absent and keeps partially read stdio lines across probe timeouts, job logs decode UTF-8 split across reads and cap/clean log files, failed schedules advance instead of retrying every tick, and HTTP response bodies are size-bounded.
- Fix LSP on Windows: normalize verbatim `\\?\` paths into file URIs, prefer PATHEXT executables (`.exe`/`.cmd`) over extensionless npm shims and spawn batch shims safely, bound LSP writes with timeouts and reset wedged sessions, and match `publishDiagnostics` by document version.
- Fix UI regressions: settings text/number/range inputs keep typed edits until blur/Enter, backups export the real `ask` approval default, checkpoint resume targets the current thread, `/todo` is recognized with or without a title, archived tasks are excluded from counts, `apply_patch` appears in Tools and Always-allow rules, and stale settings/voice/notification/panel listeners are guarded.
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
