# Larry Learn — Structural Hardening, Eviction & Polish Plan

Persisted from the first-principles codebase audit and user requirements in `Rune-Styled Socratic Learning Harness` (2026-12-06).
Every item below is tracked to completion before v0.2 / next release.

---

## Work Ownership & Parallelism Rules

- **Shared checkout, strictly disjoint file ownership** — zero overlapping files between workers.
- **Repo rules (`AGENTS.md` / `DESIGN.md`):** no automated tests (`#[test]`, `#[cfg(test)]`, `tests/`), hard `<= 800`-line file cap in `apps/desktop/`, `features/`, and workspace `crates/`, explicit state machines (no implicit `bool`/`Option`/timestamp flags), `#![forbid(unsafe_code)]` in pure crates, no `TextStyle::new` or unjustified literal radii/alphas in `features/larry-*`, zero clippy warnings (`-D warnings`).
- **Build discipline:** workers never build `opencode-desktop` or commit to git; workers run `TMPDIR=$PWD/target/tmp cargo check -p <their-crate>` once after finishing edits. Lead runs unified `apps/desktop` build, `scripts/guardrails.sh`, `scripts/clippy.sh`, and real-user end-to-end verification.

---

## Track 0 — Evict Everything Unused from the Larry Build (Lead)

User directive: *"everything thats not used must be evicted from build"*.

- [x] **0.1 Optional Cargo features for pruned upstream engines & features in `apps/desktop/Cargo.toml`:**
  - Evicted `terminal` (`libghostty-vt` + Zig toolchain), `opencode-feature-terminal-surface`, `browser-pane` (`engine`), `browser-extensions`, `opencode-feature-egg`, `opencode-feature-mcp`, and `opencode-feature-updater` from default `larry` features (`default = ["knobs", "stories", "larry"]`; gated behind optional `opencode` feature).
- [x] **0.2 Stop downloading/bundling ~100 MB dead `opencode-cli`** across macOS, Linux, and Windows release scripts (`OPENCODE_RUNE_BUNDLE_CLI=0`). (D5)
- [x] **0.3 Disable stale upstream OpenCode PGO** on macOS (`OPENCODE_RUNE_PGO_USE=0`) and Windows (`release.ps1`). (D5)
- [ ] **0.4 Remaining optional CI/workspace tuning:** remove unused `ghostty-vt` CI cache step and evaluate evicting remaining minor upstream IDE features (`opencode-feature-review`, `tab-groups`, `dictation`, `connect`).

---

## Track 1 — P0 Crashes, Data Loss, Freezes & Broken Core Loops

### 1A. ACP Client, Backend Seam & MCP Unification (Lead)
- [x] **1A.1 `larry-acp` protocol & subprocess hardening (`crates/larry-acp/`):**
  - Fixed `shell_path.rs` stdout pipe-buffer deadlock and added background `warm_user_path()`.
  - Fixed `worker.rs` sequential `command_loop` head-of-line blocking (slow RPCs spawned off loop), moved `fs/read_text_file`/`fs/write_text_file` disk I/O off `Shared::state` mutex.
  - Removed optimistic `SetModeRequested`, updated `config_options` on `SessionUpdate::ConfigOptionUpdate`, added `GitHubCopilot` to `KNOWN` providers, enforced `search_path` in `providers::detect()`, and added `InitializeOutcome::supports_mcp_http()`. *(Note: ACP `authenticate` RPC left as follow-up if an agent requires explicit auth challenge.)*
- [x] **1A.2 Unify `larry-backend` write path, session persistence & state machine (`crates/larry-backend/`):**
  - Awaits `Write::Gated` `gate` channel; `Write::Start`/`Create` allocate `ses_*` IDs and emit `Incoming::Created`; `ensure_stored` creates, auto-titles from `display_text`, and persists `session.user.message`; `Rename`/`Delete`/`Archive`/`Unarchive`/`View`/`Metadata` mutate `Store`.
  - Fixed fast-turn `PromptFinished` vs `set_running(Some)` race with full rollback + recap re-arm on error.
  - Fixed `store/replay.rs` prepending `"Nothing was said yet."` on empty sessions; fixed stale `standby`/`running` clearing on exit/error; fixed `replaying` guards on tools/plan and `turn::failed()` cleanup; added `Translator::abort_prompt`.
  - Removed fake `"cost": { "input": 0.0 }` on models; fixed `/api/session/active` object-map shape; fixed model-before-effort ordering, `default_effort` reset (`""` / `"default"`), multi-provider `/api/provider`, and `provider.updated`/`model.updated`/`agent.updated` emissions; added dynamic MCP HTTP-vs-stdio negotiation.
- [x] **1A.3 Unify `--larry-mcp-stdio` as a thin stdio→HTTP proxy & fix `larry-mcp` (`crates/larry-mcp/`):**
  - Unified `--larry-mcp-stdio` as a transparent proxy to parent app's HTTP `LarryMcp` (`/v1/tools`, `/v1/call`) with `CancelAskGuard` on disconnect and `timeout_seconds` honored on `/v1/ask`.
  - Fixed `QuestionRegistry::dismiss` wakeup race, reloaded fresh `SkillMap` after `pose()` before reveal write, added `learn_skillmap_place`, hardened `learn_grade` (no duplicate grades, choice `auto_result`, `edge_case`, `resolve_misconception`), updated `learn_review_due` & `learn_context` to FSRS `map.due(...)`, added batch `learn_graph_add`, fixed `learn_conclude` spaced gate, added `learn_plan_advance` `focus_only`, enforced open-problem withholding in `KbSource::search`, serialized KB ingests with `MarkerGuard` + `catch_unwind`, preserved finished batch jobs (cap 64), confined `learn_source_ingest` with streaming copy + non-PDF ingest, added `learn_materials_list` & `learn_materials_peek`, passed pinned objective to `CodeMode::run_in`, and tightened `learn_viz_check` leak scan.

### 1B. Desktop Shell, Viewer, Indexing & OpenCode Isolation (Lead)
- [x] **1B.1 Agent switching & UI-thread non-blocking (`apps/desktop/src/workspace/servers/`):**
  - Fixed `servers/runtime.rs` to diff `(ServerKey, base)` sets and drop stale `r.peers`; moved `AcpAgent::shutdown()` off UI thread; atomic `subject.json` writes; dual HTTP+stdio MCP descriptor negotiation; wired `larry_pedagogy::agents_md(&SubjectInfo)` on subject creation.
- [x] **1B.2 OpenCode isolation & data safety (`apps/desktop/src/`):**
  - Disabled OpenCode Desktop data/tab import under `larry`; cleaned OpenCode paths & macOS autosave name (`LarryLearnMain`); protected `<data>/library` from Windows `--delete-data` uninstall.
- [x] **1B.3 Core navigation & Composer UX (`apps/desktop/src/` & `crates/session-view/`):**
  - Fixed `+` / `⌘T` / `New session` to route into active/first subject's ACP server (or open New Subject dialog); wired `ReviewDue`, `Practice`, `NewObjective` to their real modes; excluded ACP models from `is_free()` (stopping Unpaid dialog hijack); added mode descriptions to the Mode picker; wired mid-session mode-switch transitions (`framed_for`); fixed `ImportEvent::Landed` refusal toasts. *(Follow-up: optional inline composer ACP Agent switch chip beside Mode/Model/Effort.)*
- [x] **1B.4 Source Viewer, Indexing, Annotations, Ask & Viz Fixes (`apps/desktop/src/surfaces/larry/`):**
  - Switched metadata reads to `Kb::open_metadata_only` + stored `all_sections()`; shared `<data>/models` cache; added indexable `.md`/`.txt`/`.tex`/`.html`; fixed `Index::Moved` clobber; moved file picker to immediate frame & `fs::copy` off UI thread; unified `sources.rs::slug` with `larry_kb::layout::slug` + recursive slug fallback; fixed anchor chip folio vs PDF page.
  - Fixed HiDPI render loop (clamped `wanted_width` to `64..=3000` minus `OUTLINE_W`), eliminated 46 MiB cache-hit RGBA re-upload (`Landed::Cached`), bounded `open.text` & evicted closed PDF tabs, fixed `page_points`.
  - Throttled `annotate::poll` to 1s, fixed eraser cache invalidation (`read = None`), protected `drawing` during active ink group; wired `VizHost::saved`; filtered `pending_questions` by active subject/session, implemented `SaveState` -> clipboard + toast, delayed reveal settlement for 2s Undo window, wired `LessonData::with_question_open`, registered `EscapeLayer` for New Subject dialog & annotation bar.

---

## Track 2 — DeepSeek V4.1 Flash (Mistral Vibe) Swarm Tasks (Disjoint Leaf Crates)

### Worker D1 (`codemode-fixes`) — `crates/larry-codemode/src/`
- [x] **D1.1** Erase `TSTypeAliasDeclaration`, `TSInterfaceDeclaration`, `TSEnumDeclaration`, `TSNamespaceDeclaration`, `TSImportEqualsDeclaration` in `strip.rs`.
- [x] **D1.2** Accept optional string OR `{ objective }` in `api/skillmap.rs` and `api/plan.rs` (matching `larry.d.ts`).
- [x] **D1.3** Clean up `"subskill:<id>"` tag handling in `api/graph.rs` + expose `subskills` in `types.rs` + pinned objective `CodeMode::run_in`.

### Worker D2 (`viz-fixes`) — `viz_skill.md`, `opencode-plugin-runtime/src/{viz,inline}/`, `session-view/src/viz/mod.rs`
- [x] **D2.1** Fix all 3 exemplars in `crates/larry-pedagogy/prompts/viz_skill.md` (`ui.plot({ ..., series: [...] })`).
- [x] **D2.2** Fix `crates/opencode-plugin-runtime/src/viz/sampler.js` (`area` + `fn` keeps `kind = "area"`).
- [x] **D2.3** Fix `crates/session-view/src/viz/mod.rs` LRU eviction and surface `script.error()` when `Paused`.
- [x] **D2.4** Harden `crates/opencode-plugin-runtime/src/inline/sandbox.rs` (`@rune/ui.__budget`, block `@rune/signal`) and bound `MAX_SHAPES = 512`, `MAX_SERIES = 32`, `MAX_POINTS = 1024` in `viz/canvas.rs` & `viz/plot.rs` + documented in `docs/larry/VIZ.md`.

### Worker D3 (`library-fsrs-import`) — `crates/larry-library/src/`
- [x] **D3.1** Fix retroactive cold-pass invalidation in `evidence.rs` (`last_told_before`).
- [x] **D3.2** Call `memory::refresh(subskill)` in `history.rs` on reveal so *Just tell me* applies FSRS `Rating::Again`.
- [x] **D3.3** Ignore empty `session_id` (`Some("")` → `None`) in `history.rs` / `memory.rs`.
- [x] **D3.4** Fix off-by-one dependency corruption in `import/codex_learn.rs` when blank rows are skipped.
- [x] **D3.5** Remove stale `<!-- TODO(larry-pedagogy) -->` comment from `templates.rs` and fixtures.

### Worker D4 (`kb-correctness`) — `crates/larry-kb/src/`
- [x] **D4.1** Unify `media.rs` PDFium loader through `render::library_and_path` and remove double Y-flip.
- [x] **D4.2** Fix UTF-8 char-index & span matching in `render.rs` (`chunk_rects`).
- [x] **D4.3** Preserve multi-source outlines in `sources/index.md` (`sections` table) and tutor edits in `catalog.md`.
- [x] **D4.4** Add `PRAGMA busy_timeout = 5000`, truly `READ_ONLY` `Store::open_existing`, and `Kb::open_metadata_only`.
- [x] **D4.5** Add atomic locked model staging + zero-vector backfill in `embed.rs`/`kb.rs`, and real `win-arm64` PDFium SHA-256 pin + `0o755` chmod in `pdfium.rs`.
- [x] **D4.6** Fix half-open intervals in `gate.rs`, expand `MATH_FONTS` in `math.rs`, fix `folio_votes` window in `extract.rs`, include `ordinal` in chunk ID, and add `.md`/`.txt`/`.tex`/`.html` ingest (`text.rs`).

### Worker D5 (`licensing-ci-hygiene`) — CI/Release, Packaging, Licensing & Settings
- [x] **D5.1** `.github/workflows/release.yml`: set `OPENCODE_RUNE_PGO_USE: "0"` and `OPENCODE_RUNE_BUNDLE_CLI: "0"`, add macOS notarization & stapling before DMG/ZIP, add `com.apple.security.cs.disable-library-validation` to `.github/release/larry-learn.entitlements`.
- [x] **D5.2** `apps/desktop/scripts/build-app.sh`, `package-linux.sh`, `scripts/release/{free-disk.sh,package-linux-tarball.sh,package-windows.ps1}`: default `OPENCODE_RUNE_BUNDLE_CLI=0`, `URL_SCHEME=larry-learn`, clean packaging & disk cleanup.
- [x] **D5.3** `crates/larry-pedagogy/NOTICE.md`, `THIRD_PARTY_NOTICES.md`, `SECURITY.md`: fix AGPL license path & attributions.
- [x] **D5.4** `features/settings/src/{shell.rs,pages/about.rs,pages/general.rs,search/mod.rs}`: hide OpenCode-only Settings tabs/rows/search entries under `larry`, update feedback link & AGPL-3.0 §5(d) About page.

### Worker D6 (`larry-ui-features-polish`) — `features/larry-{library,lesson,ask,sources}/src/`
- [x] **D6.1** `features/larry-library/src/`: fixed Library Home & Subject Dashboard scrolling (`tokens.rs` `.min_h(height)` + `lib.rs` `.h_full().grow(1.0).min_h(0.0)`), added clean first-run card, tucked Tutor picker under title, fixed empty-agents copy, exposed `Event::ArchiveSubject`.
- [x] **D6.2** `features/larry-lesson/src/`: audited & polished Lesson, Curriculum, and Sources headers (fixed blank Lesson title + deduped subtitle, guaranteed Curriculum header title & subtitle + clean `·` separator + unique `unit-block` keys, renamed Sources header, preserved expanded outlines on `DataChanged`, row click opens file & chevron toggles outline, fixed `index.md` indent & syllabus path & recursive `sources/` scan).
- [x] **D6.3** `features/larry-ask/src/`: fixed `Undo` button enabled during `Stage::Revealed`, seeded `Fields` from restored draft on `QuestionArrived`.
- [x] **D6.4** `features/larry-sources/src/`: wired highlight washes & Notes rows to `annotate::Event::Open`, preserved annotation metadata on commit, fixed `ink::outline` hairline width, fixed `Select` drag-selection & dark Graphite swatch ring, clamped floating bar/editor to page box, fixed `SourceKind::Text` early return, `#chunk`/`#sec` navigation, `Ready.width` guard, and Retry on `Failed`.

---

## Track 3 — Post-Completion Right-Panel Craft Audit & Verification (Lead)

- [x] Inspected Lesson, Curriculum, Sources, Source Viewer, Library Home, Subject Dashboard, and Settings About visually via headless Rune renders in light & dark themes; fixed missing Lesson header title, duplicate subtitle, Curriculum duplicate keys & objective metadata spacing, Source Viewer header rhythm, and Library 0-pt scroll viewport warning (zero Rune warnings on final capture).
- [x] Passed `scripts/guardrails.sh` (12/12), `cargo clippy --no-deps -- -D warnings` across all modified crates + `opencode-desktop`, and `cargo build --profile dev-fast -p opencode-desktop`. *(Live interactive ACP session smoke test with real user credentials left for interactive desktop launch.)*
