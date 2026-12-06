# Integration checklist (apps/desktop)

The orchestrator keeps this list. Every item is a change in `apps/desktop/**`, which waits until worker F (rebrand)
releases the desktop build. Each line gives its source.

## Seam and backend
- [ ] `workspace/system/errors.rs:33`: add a `WireKind::Unsupported` arm. The desktop won't compile without it (WP-A). Queued to F.
- [ ] Add `larry-backend = { path = "../../crates/larry-backend" }` to apps/desktop/Cargo.toml. Construct `AcpAgent` from the server
      registry as one `Listed { key, server: Server::with_backend(base, Arc::new(agent)) }` per subject (BACKEND_SEAM §3.2, WP-B).
- [ ] Spawn the Larry MCP server per ACP session. Pass `LarryMcp::acp_server_descriptor()` in `session/new.mcpServers`.
      Vibe gets the stdio variant: the app binary must handle `--larry-mcp-stdio` (larry-mcp `serve_stdio`) (C).

## Pickers and docks (WP-D)
- [ ] `shell/view/composer.rs:112`: implement `DockHost::dock_permission_offers(id) -> Vec<String>` from
      `Pending::Permission.options`.
- [ ] `stories/composer/auto_accept.rs:24`: add `options: Vec::new()` to the `Pending::Permission` literal.
- [ ] Choosing a Larry mode sends `larry_pedagogy::session_preamble(mode)` as the first-prompt preamble. It is never a provider `set_mode`.
- [ ] Snap these stories:
  - `Composer/Pickers` with configOptions only, then with `/api/agent` = `[]`, which should show seven pedagogy rows
  - the permission dock with 2 offered options
  - the HTTP permission story, which must be unchanged

## Prune (docs/larry/PRUNE.md §6)
- [ ] Half A: plugins, build.rs, i18n. Half B: 25 Rust registrations wrapped in `if !cfg!(feature = "larry")`. Run them as two workers in parallel.

## New Larry surfaces (PRUNE.md §4)
- [x] features/larry-library (Library home + subject dashboard), features/larry-lesson (lesson panel), features/larry-ask
      (question dock + command bar): add the kernel, StateSlots and route lines. — `surfaces/larry/` (`library`, `lesson`,
      `ask`), registered by `LarryFeature` in `kernel::build` under `if cfg!(feature = "larry")`. Home *is* the library
      (the machine's page is the navigation), so there are no new route variants; the lesson panel is a native panel
      provider (`larry-lesson:lesson`) beside the plugins; the dock draws from `composer_face`. The two levers a shot
      uses to reach a page without a press are `--larry-subject <slug>` and `--larry-dock`.
- [x] Wire `learn_ask` to the question dock: `LarryMcp::pending_questions` / `answer_question` / `cancel_question`. —
      `servers::acp::mcp()` exposes the app's server; `surfaces/larry/ask.rs` polls it, answers with `answer_question`,
      dismisses with `cancel_question`, and closes the dock with `HostAck` when the call returns. *Just tell me* is sent
      as a `revealed` answer; `retract` and *Save state* stay unwired (`learn_state_export` is the tutor's call).

## Release (docs/larry/RELEASING.md)
- [ ] `scripts/build-app.sh` and `bundle.sh`: `--version` string, the `.app` name, the bundle id and the icon. Windows `apps/installer/scripts/package.ps1`
      naming. Queued to F.
- [ ] Update the `env:` block of `.github/workflows/release.yml` (APP_BIN, WIN_EXE, WIN_DLL, BIN_NAME, APP_NAME, BUNDLE_ID,
      URL scheme) if F renames binaries.
- [ ] Remove personal `/home/<user>` paths from tracked files before the first push (the repo is public).
