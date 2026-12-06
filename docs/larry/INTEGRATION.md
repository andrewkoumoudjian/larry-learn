# Integration in `apps/desktop`

What the Larry build wires, and where each piece lives. The backend's design is
[`BACKEND_SEAM.md`](BACKEND_SEAM.md); what the `larry` feature prunes is [`PRUNE.md`](PRUNE.md).

## Seam and backend

- `larry-backend` (the ACP backend behind `opencode_kit::client::Server`) is a dependency of
  `apps/desktop`. `workspace/servers/acp/` builds one listed server per subject from the server
  registry, each with the agent as its backend ([`BACKEND_SEAM.md`](BACKEND_SEAM.md) §3.2).
- `workspace/system/errors.rs` answers a read the backend doesn't serve with
  `WireKind::Unsupported` ("This backend doesn't answer that."), so an ACP session renders rather
  than failing.
- Every ACP `session/new` is given the app's MCP server: `larry_mcp::LarryMcp::acp_server_descriptor()`
  over HTTP, and the app binary's own `--larry-mcp-stdio` child over stdio
  ([`BACKEND_SEAM.md`](BACKEND_SEAM.md) §7).

## Pickers and docks

- `shell/view/composer.rs` implements `DockHost::dock_permission_offers` from
  `Pending::Permission.options`, so a permission request draws the options its agent offered.
- Choosing a Larry mode sends `larry_pedagogy::session_preamble(mode, context)` as the first
  prompt's preamble. It is never a provider `set_mode`.

## Prune

Both halves are in: the plugins, `build.rs` and i18n changes, and the Rust registrations behind
`if !cfg!(feature = "larry")` ([`PRUNE.md`](PRUNE.md) §6). With the feature off, every
registration's text is still in the source, which is what `scripts/tables-check.sh` reads.

## Larry surfaces

- `features/larry-library`, `features/larry-lesson`, `features/larry-ask` and
  `features/larry-sources` add their kernel, `StateSlots` and route lines, registered by
  `LarryFeature` (`surfaces/larry/`) in `kernel::build` under `if cfg!(feature = "larry")`.
  Home *is* the library, so there is no new route variant; the lesson panel is a native panel
  provider (`larry-lesson:lesson`) beside the plugins; the dock draws from `composer_face`. The two
  levers a shot uses to reach a page without a press are `--larry-subject <slug>` and `--larry-dock`.
- `learn_ask` reaches the question dock through `LarryMcp::pending_questions` / `answer_question` /
  `cancel_question`: `servers::acp::mcp()` exposes the app's server, `surfaces/larry/ask.rs` polls it,
  answers with `answer_question`, dismisses with `cancel_question`, and closes the dock with
  `HostAck` when the call returns. *Just tell me* is sent as a `revealed` answer; `retract` and
  *Save state* stay unwired (`learn_state_export` is the tutor's call).

## Release

The names the pipeline reads out of `apps/**` are in [`BUILDING.md`](BUILDING.md) §11 and the
pipeline itself in [`RELEASING.md`](RELEASING.md): `apps/desktop/scripts/build-app.sh` and
`bundle.sh`, the Linux packaging, `apps/installer/scripts/package.ps1`, and the `env:` block of
`.github/workflows/release.yml`.
