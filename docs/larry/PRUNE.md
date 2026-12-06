# PRUNE — the opencode-only surfaces, and the exact edits that remove them

Worker WP-E1 ("audit"). Read-only research; this file is the only thing written.

Read after: [`PLAN.md`](PLAN.md) §1, [`SOCRATIC.md`](SOCRATIC.md) §3.4,
[`BACKEND_SEAM.md`](BACKEND_SEAM.md) §3.5, §4 "WP-E" and §5. Every file:line here was checked
against the working tree on 2026-12-06 (UTC), not against `main` — see §7.

The short version:

> Two mechanisms do all the work, and one rule keeps them from breaking the app. **Remove the
> plugin's `plugin.toml`** to unregister its UI (zero Rust). **Wrap the feature's *contributions*
> in `if !cfg!(feature = "larry") { … }`** — its command, its overlays, its schedule, its setup —
> to unregister the Rust behind it. **Never wrap `register_slot` and never wrap a type.** Well over
> 150 call sites read those slots across the tree and `StateSlots::get` **panics** on an
> unregistered slot (`crates/opencode-kernel/src/slots.rs:93-97` via `:165` and `:267-273`), so a
> `#[cfg]` around `b.with_feature(...)` alone is a crash, not a prune. The learner sees fewer
> commands, menus, panels and settings pages; the app still has every type it compiles against.

---

## 0. Ground rules

### 0.1 What "the surface is gone" means

A surface is gone when *nothing draws it and nothing offers it*: no command in the palette, no `/`
command, no keybinding, no `+` row, no panel, no settings page, no settings-search hit, no overlay,
no titlebar pill, no route reachable from the UI. The type, the slot and the module stay compiled.
That is what keeps the patch mechanical: no call site changes, no dead-code warnings, no table
edits.

### 0.2 The four levers

| Lever | Where | Cost | Use it for |
| --- | --- | --- | --- |
| **P** — remove `plugins/<id>/plugin.toml` | `plugins/` | zero Rust | every JS panel, `+` row, `session.panel` item, `AddCommand`, settings page, settings-search row, plugin locale catalogs — all at once |
| **R** — `if !cfg!(feature = "larry") { … }` around contributions in a `Feature::register` body | `apps/desktop/src/**` | one wrap per contribution | the Rust engine's command / overlay / schedule / setup |
| **S** — a row guard where a shell view offers the surface | `shell/view/**`, `features/settings/**` | one wrap per row | nav rows, settings-rail entries, keymap rows |
| **X** — a scrub in the `ui.json` reader | `features/panels/src/persist.rs` | one `const` + one call | saved tab keys of a plugin that no longer exists (§2.3) |

### 0.3 Nothing may `#[cfg]` a registration line (this is WP-E risk 1, spelled out)

`scripts/guardrails/tables-check.mjs` reads the tree **as text**: `stripRust` blanks comments only
(`scripts/guardrails/rust-scan.mjs:19-23`), and `gitLsFiles(root, "apps/desktop/src/*.rs")`
(`tables-check.mjs:35`) matches nested paths, so a file that is `#[cfg]`-ed out is still scanned.

* **The two `#[cfg]` forms are safe.** `#[cfg(feature = "larry")] b.add_command(…)` and
  `if !cfg!(feature = "larry") { b.add_command(…) }` both leave the call's *text* in the file, so
  the command is still "registered" to the checker and its `order::` constant is still "used"
  (`tables-check.mjs:203-207`). Same for `STORY_LIST` (`:108-119`).
* **Deleting one side breaks it.** Remove the `CommandEntry::…` call and its `order::X` constant
  becomes "defined but unused by any registered command" (`tables-check.mjs:205`). Remove the
  constant first and the call reports an unknown constant (`:184`). Delete a story module and
  `stories/order.rs` keeps the entry — "listed in ORDER but not registered in STORY_LIST"
  (`:108-111`). So: **wrap, never delete**, or delete both sides in the same commit.
* **Prefer `if !cfg!(feature = "larry")` over `#[cfg(not(feature = "larry"))]`** for the bodies.
  `#[cfg]` on a `pub struct ReviewFeature` in a private module makes the struct unreachable, which
  `scripts/clippy.sh` (`-D warnings`, line 2) reports as `dead_code`. `if !cfg!(…)` keeps the
  identifier named, so nothing is dead and no `#[allow]` is needed anywhere.
* **Both configurations must compile.** `scripts/clippy.sh:3-10` builds opencode-desktop with
  `--no-default-features --features knobs`, which is exactly `larry` off — today's opencode-rune
  code. `apps/web` depends on `opencode-desktop` with `default-features = false`
  (`apps/web/Cargo.toml:18`), so the `wasm32` build is the opencode side too. Adding `larry` to
  `default` therefore leaves every existing build path compiling unchanged, and the Larry build is
  the one that prunes.

Adding the flag is one line, next to the `office` precedent:

```toml
# apps/desktop/Cargo.toml:20
default = ["knobs", "office", "stories", "larry"]
# …
# Larry Learn: one switch that EXCLUDES the opencode-only surfaces (docs/larry/PRUNE.md).
larry = []
```

### 0.4 The two conventions this document uses

* `R(feature.review)` means: in that `Feature::register` body, keep `builder.register_slot(&REVIEW)`
  and wrap the rest in `if !cfg!(feature = "larry") { … }`.
* "persisted state" always means a value already written by today's build that the new build will
  read: `ui.json` side-tab keys (`features/panels/src/persist.rs`), the app's saved-state document
  (`features/restore/`: tabs, drafts, prompt history), plugin `[[stores]]` rows
  (`crates/opencode-plugin-spec`), and settings values in `opencode-storage`.

---

## 1. The surfaces

32 rows. "Persisted" names only what can dangle; "Tables" names what `scripts/tables-check.sh`
would report if the edit went wrong.

| # | Surface | Registered at | The gating edit | Persisted state that may reference it | Tables affected |
| --- | --- | --- | --- | --- | --- |
| 1 | **Terminal panel** — its tab, `+` row, narrow view | plugin `plugins/terminal/plugin.toml:2-6`; panel id `main` (`plugins/terminal/init.js:66`); `+`/launcher row `plugins/terminal/init.js:169` | **P**: remove `plugins/terminal/plugin.toml` | side-tab key `terminal:main` in `ui.json` (`features/panels/src/persist.rs:52-89`) | none (JS) |
| 2 | **Terminal Rust host** — paste dialog, OSC-8 link dialog, `terminal.poll` | `TerminalSurfaceFeature`, `kernel.rs:135`; body `surfaces/terminal/mod.rs:452-486`, `register` at `:459` | **R(feature.terminal-surface)**: keep `register_slot(&TERMINAL)` (`:460`); wrap the two `register_overlay`s (`:461-479`) and the `schedule` (`:482-486`) | none | `order.rs`: no constant belongs to this feature |
| 3 | **Terminal commands & keys** — `terminal.toggle` (Ctrl and the grave key), `terminal.new`, `/terminal` | `plugins/terminal/init.js:119,134`; slash name in `features/composer-input/src/slash.rs:31`; terminal keys `crates/opencode-ui/src/keymap/mod.rs:291-294` | **P** covers all three. `Section::Terminal` (`keymap/mod.rs:139`) then has no *listed* row, and `pages/shortcuts.rs:260-272` skips an empty group | none — `tables-check.sh` does not read `plugins/` |
| 4 | **Review / Changes panel** — change tree, per-file diff, narrow Changes | plugin `plugins/review/plugin.toml:2-6` (+ `[[stores]]` `:8-15`); tab id `"changes"` (`plugins/review/init.js:12`); `+` row `plugins/review/init.js:107`; command `:92` | **P**: remove the `plugin.toml` | side-tab key `review:changes`; `review`'s own stores `diff`/`panel`/`session` | none |
| 5 | **Review Rust host** — `REVIEW` slot, `review.poll` | `ReviewFeature`, `kernel.rs:129`; body `surfaces/review/mod.rs:219-235`, `register` at `:226` | **R(feature.review)**: keep `register_slot(&REVIEW)` (`:227`) — **80 reads in 15 files**, e.g. `shell/panels.rs:207`, `plugin_host/native/diff.rs`, `session/timeline/tool_open.rs`, `shell/view/location_card.rs`. Wrap `add_setup` (`:228`) and the schedule (`:231-234`) | none | none |
| 6 | **Rewind / revert** — the timeline's revert chip and its menu entries | `session/timeline/rewind.rs`; entries gated on `SessionInfo.revert.is_some()` (BACKEND_SEAM §5) | **no edit needed**: the ACP backend leaves `SessionInfo.revert` `None` (§3.5), so the chip never draws. Nothing to gate | `SessionInfo.revert` in the store is always `None` | story `"Timeline/Rewind"` stays registered — keep it in `stories/order.rs:51` |
| 7 | **VCS chips** — branch picker, location card, `session.location.select` ⌥⌘O, `session.branch.choose` ⌥⌘B | `WorkspaceToolsFeature`, `kernel.rs:138`; body `workspace/lifecycle/new_worktree.rs:286-353`, `register` at `:294`; commands `:301-320`; picker overlay `:321-329`; keymap `crates/opencode-ui/src/keymap/mod.rs:310-311`; settings page `features/settings/src/pages/worktrees.rs` | **R(feature.workspace_tools)** around **only** the two commands (`:301-320`), the `overlay.worktree_picker` (`:321-329`) and the `workspace_tools.branch_picker` schedule (`:339-345`). **Keep** `register_slot(&NEW_WORKTREE)` (`:296`, 11 reads in 9 files: `shell/view/header.rs`, `session/inbox/snap.rs`, `shell/panels.rs:208`, …), `FULLTEXT`, `HOME_SEARCH` and `RUNE_MCP` — Larry needs search and its own MCP client. Then **S**: drop `Page::Worktrees` from the settings rail (§6.2) | side-tab keys are plugins-only; `SessionInfo.worktree` in the store | none; the two `order::` constants (`order.rs:38-39`) stay, unused in the Larry build but still *used* textually |
| 8 | **Browser panel** — page tabs, address bar, device toolbar, new tab page, browser settings page, element picker notes, `Open browser`, `/browser` | plugin `plugins/browser/plugin.toml:2-20`; panel id `main` (`plugins/browser/init.js:26`); `+` row `:1583`; commands `:1457,1475` | **P**: remove the `plugin.toml` | side-tab key `browser:main`; stores `history`, `preferences`, `extensions` | none |
| 9 | **Browser Rust engine** — CEF sidecar install, RPC, page prompts | `BrowserFeature` `kernel.rs:104-105`, `BrowserRpcFeature` `:106-107`; bodies `surfaces/browser/mod.rs`; the `#[cfg(not(wasm32))]` calls in `session/inbox/send.rs:173-176` (BACKEND_SEAM §5 says `:177-180`; the working tree has moved two lines) | **R(feature.browser)**: keep both `register_slot`s, wrap their schedules/overlays. Leave `apps/browser-engine` out of packaging separately. Note `browser` in `apps/desktop/Cargo.toml:27` is **not** the switch: `browser-pane` is a hard per-target dependency (`:106,135,146,150`) | none | none |
| 10 | **Browser engine download pill** — "Browser needs a one-time download" | `plugin_host/ui/titlebar_pill.rs`; strings are the `rune.browser.engine.*` block (`crates/opencode-i18n/locales/rune/en.json:40-71`) | **P** (the plugin draws the pill) + delete that block (§5.2 group B) | download progress in `opencode-storage` | i18n: delete from `en.json` **and all 62 other `rune/*.json`** |
| 11 | **Office preview** — Word/Excel/PowerPoint | `OfficeFeature` `kernel.rs:100-101` (`#[cfg(feature = "office")]`, the precedent); `features/office`; plugin `plugins/microsoft-office/plugin.toml:2-6`; `crates/office-preview`, `apps/office-engine` | **already done**: drop `"office"` from `default` (`apps/desktop/Cargo.toml:20`) and remove the plugin's `plugin.toml`. Zero new code | none: office renders *inside* the file view, it has no tab key | none |
| 12 | **MCP management dialog** — `mcp.toggle` ⌘;, `/mcp` | `McpFeature` `kernel.rs:119`; body `dialogs/mcp.rs:123-165`, `register` at `:130`; command `:132-142`; sign-in overlay `:156-164`; keymap `crates/opencode-ui/src/keymap/mod.rs:307` | **R(feature.mcp)**: keep `register_slot(&MCP)` (`:131`) — read at `plugin_host/bridge/servers.rs:424`, `shell/commands/type_to_compose.rs` — wrap both overlays (`:143-155`, `:156-164`). There is **no MCP settings page** in this tree (`features/settings/src/pages/mod.rs:41-62`); the dialog is the whole surface | `MCP` state is memory-only; `plugins/details` keeps no store | none |
| 13 | **`plugins/details`** — the header popover listing the server's MCP servers, plugins and skills | plugin `plugins/details/plugin.toml:2-7`; `plugins/details/init.js` | **P**: remove the `plugin.toml` | none | none |
| 14 | **Provider connect / auth dialogs** — Connect, plan welcome, usage limit, unpaid | `ConnectFeature` `kernel.rs:110`; body `dialogs/connect.rs:331-393`, `register` at `:338`; command `:342-352` (`/connect`); four overlays `:353-391` | **R(feature.connect)**: keep `register_slot(&CONNECT)` **and** `register_slot(&CATALOGS)` (`:339-341`) — the model picker reads them (`session/composer/pickers/mod.rs:77-92`) and `unpaid::open` is called from `:154`. Wrap the command and the four overlays only. Replace the entry point with an ACP `authenticate` action (BACKEND_SEAM §3.5) | `CATALOGS` memory-only; provider credentials in `opencode-storage` stay and are simply unused | none |
| 15 | **Free-limit panel** — replaces the composer when OpenCode Zen's free usage runs out | `FreeLimitFeature` `kernel.rs:115`; view `session/composer/free_limit.rs:1-8` | **R(feature.composer-input)** or its own body: wrap `register_slot` (unused outside its module — grep `free_limit::`) and the panel branch. ACP agents bring their own auth, so the refusal never arrives | `provider.free-limit` state in `opencode-storage` | none |
| 16 | **Updater** — titlebar pill, Settings › Updates, "Check for Updates…", What's New | plugin `plugins/updater/plugin.toml:2-47` (4 `[[settings_search]]` rows at `:25-46`); `UpdaterFeature` `kernel.rs:102-103`, body `surfaces/updater.rs:362-406`, `register` at `:372`; Rust settings fallback `dialogs/settings/updater_fallback.rs:162-164`; menu `shell/menus/menubar.rs:2` | **P** for the pill and page, **R(feature.updater)** to keep `register_slot(&UPDATER)` (`:373`, read from `shell/panels.rs:203` via `crate::updater::revision_untracked`) and wrap the two schedules (`:374-396`, `:397-400`) and `add_close` (`:401-404`). **S** the fallback rows (`updater_fallback.rs:162-164`) | `plugins/updater` stores `releaseNotes`, `autoCheck`, `installOnQuit`, `seen` (harmless once unread) | none |
| 17 | **Telemetry** | `crates/opencode-platform/src/telemetry.rs:59-67` | **already neutralised by F in the working tree**: `_ => false` (the default is off, `OPENCODE_RUNE_OTEL=1` opts in). Nothing for WP-E | none | none |
| 18 | **Worktrees settings page** — disk usage, cleanup, delete | `features/settings/src/pages/worktrees.rs`; rail `features/settings/src/shell.rs:27`; route parse `features/settings/src/pages/mod.rs:90`; search keywords `features/settings/src/search/mod.rs:193` | **S**: delete `Page::Worktrees` from the `server` vec (`shell.rs:27`). That is the single point: `search::index` iterates `crate::shell::groups(s)` (`search/mod.rs:187`), so the page leaves settings search with it | the saved `?tab=worktrees` opens General instead once `parse` maps it (`pages/mod.rs:90` → keep the arm, it is unreachable from the rail) | none |
| 19 | **Pairing** — Settings › Pairing, QR code, remote access, keep-screen-awake | plugin `plugins/pairing/plugin.toml:2-16` | **P**: remove the `plugin.toml`. Its settings page is `Page::Plugin("pairing")`, so the rail row goes too | stores `keepScreenActive`, `address`; `servers.json` pairing entries | none |
| 20 | **SSH servers** — Add SSH server, tunnels, sign-in, Settings › Servers rows | plugin `plugins/ssh/plugin.toml:2-12`; menu items `plugins/ssh/init.js:302,322,344` | **P**: remove the `plugin.toml` | store `servers` | none |
| 21 | **WSL servers** | plugin `plugins/wsl/plugin.toml:2-13`; rows `plugins/wsl/init.js:108,120` | **P**: remove the `plugin.toml` | store `servers` | none |
| 22 | **Usage** — "View your OpenCode Go allowance and Console budgets" | plugin `plugins/usage/plugin.toml:2-7`; page `plugins/usage/view.js`; Console link `crates/opencode-kit/src/model/console_extensions.rs:15` (`https://opencode.ai/console`) | **P**: remove the `plugin.toml`. The Rust `console_link` page (`features/settings/src/pages/console_link.rs`) is only reached from it | none | none |
| 23 | **Automations** — screen, clock nav rows, run-now/pause/delete, `⌘K` entry | `AutomationsFeature` `kernel.rs:98`, body `surfaces/automations/mod.rs:213-243`, `register` at `:220`; command `:222-230`; route `shell/nav/route.rs:29-30`; titlebar button `shell/view/titlebar.rs:159-165`; sidebar row `shell/view/sidebar.rs:352-357`; home chip `shell/view/home/list.rs:18` | **R(feature.automations)**: keep `register_slot(&AUTOMATIONS)` (`:221`); wrap the command (`:222-230`), the delete overlay (`:231-238`) and `automations.poll` (`:239-241`). **S** the three nav sites (`titlebar.rs:159-165`, `sidebar.rs:352-357`, `home/list.rs:18-25`). Keep the `Route::Automations` **variant** so route parsing and `--route` still compile | none: automations live on the server, not in `ui.json` | `order::AUTOMATIONS` (`order.rs:28`) — the wrapped call keeps it used |
| 24 | **GitHub PR / issue chips** — the browser new-tab session links' title and status | `plugin_host/native/browser/github_pr.rs:1-4`; the only callers are `plugin_host/native/browser/session_links/mod.rs:21,318,320` | falls out with **P** for `plugins/browser` (nothing draws it) **and** with **R(feature.browser)** if the native module is gated with it. No separate edit | none | none |
| 25 | **Debug bar** — turn timings, motion tools, memory diagnostics, plugin console, heap snapshots | plugin `plugins/debug/plugin.toml:2-15`; Rust side `shell/diag/*` | **P** for a Larry release build. Keep the directory for `--fixture`/diagnosis, and put the id in the build.rs skip list (§2.2) so `--story` builds can still ask for it | store `bar`, `memory` | none |
| 26 | **Perf panel** — live frame timing, stage attribution, memory monitor | plugin `plugins/perf/plugin.toml:2-19` | **P**, as row 25. `scripts/guardrails/text-clip.mjs:20` skips `plugins/perf/`; that entry is only a filter, so leaving the directory in place is harmless either way | stores `edge`, `compact`, `lastPane` | none |
| 27 | **Egg** — a startup easter egg that draws over the draft page | `EggFeature` `kernel.rs:99`, `surfaces/egg.rs`; drawn from `shell/view/draft.rs:48-69` | **R(feature.egg)**: keep `register_slot(&EGG)` (read at `shell/view/mod.rs:652`, `draft.rs:48`), wrap the rest. `order::EGG_PLAY` (`order.rs:88`) is its palette row and goes with it, wrapped | none | `order::EGG_PLAY` — same rule |
| 28 | **Settings pages** (aggregate) | rail `features/settings/src/shell.rs:25-41`; pages `features/settings/src/pages/mod.rs:41-62`; plugin pages via `Page::Plugin(id)` (`shell.rs:29-36`) | The only Rust-side page WP-E removes is `Worktrees` (row 18). `Servers` loses its content (rows 20-21) but keeps its page (`pages/servers.rs` shows one local entry). `Providers`/`Models`/`Extensions`/`Projects` stay: WP-D needs the provider catalog | none | none |
| 29 | **Command palette** (aggregate) | every `builder.add_command` — 17 files; order table `shell/commands/order.rs` | Each row above wraps its own; there is no separate palette edit. The palette reads `App::catalog()`, so a wrapped command simply is not there | saved `keybinds` overrides for a removed command id (inert) | `order.rs` consts: wrap the call, never the const |
| 30 | **Slash commands** (aggregate) | `features/composer-input/src/slash.rs:31` (`ORDER`), fed by each command's `.slash("…")` | `/terminal`, `/mcp`, `/connect` disappear with their commands. `ORDER` keeps the three names: it is a fixed `[&str; 14]`, and a name with no command is only a sort position. Optionally trim to 11 | prompt history may hold `/connect …` (inert) | none |
| 31 | **Keyboard shortcuts** (aggregate) | `crates/opencode-ui/src/keymap/mod.rs:178-313` (the `ROWS`/`BINDS` table); Settings › Shortcuts renders it (`features/settings/src/pages/shortcuts.rs:174-176,260-272`) | Nothing to edit: the removed chords are either plugin commands (`terminal.toggle`, `terminal.new`, `browser.*`, `review.toggle`) or `hidden(...)` rows that `Settings › Shortcuts` never lists (`shortcuts.rs:174-176` filters `b.listed`). `⌘;` for MCP (`keymap/mod.rs:307`) is a *listed* row — wrap it **S** so the chord does not appear with nothing behind it | `keybinds` overrides in `opencode-storage` (inert) | none |
| 32 | **Jobs** — `/api/experimental/{job,automation}` events | nothing to gate: the events simply never arrive from ACP. **`workspace/lifecycle/jobs.rs` is not this** — it is the app's own off-thread job queue and every page needs it | nothing | nothing | none |

Judgement calls, listed rather than decided (they are not opencode-only, so they are not in the 32):

* `plugins/context` — the context-window ring is genuinely useful; its Context tab also shows the
  **system prompt and raw messages**, which for Larry is the pedagogy preamble. Keep the ring, hide
  the tab, or drop the plugin: a call for the pedagogy owner (E), not the prune.
* `plugins/goal` — `/goal` above the composer duplicates the library's objective
  (`<subject>/objectives/<slug>/objective.json`). Recommend dropping it when the forecast panel
  lands; today it is only vocabulary.
* `plugins/btw` — `/btw` opens a one-shot side question. That is roughly Larry's Ask mode; keep it
  and let the mode picker own the words.
* `plugins/sources` — a turn's web searches in a tab. It supports the evidence chain
  (`graph/propositions.jsonl` has `sources`), so keep it.
* `plugins/file`, `plugins/rune-ui` — **keep**, see §3.
* `plugins/glitch` / `surfaces/glitch` (`⌘⇧⌥R`, Settings › Developer) and `plugins/perf` — keep for
  diagnosis, hide from the release build.

---

## 2. Plugins: what to remove, and how `build.rs` embeds them

### 2.1 The set

18 directories under `plugins/` carry a `plugin.toml` today, and `apps/desktop/build.rs:155-158`
embeds exactly those: `browser`, `btw`, `context`, `debug`, `details`, `file`, `goal`,
`microsoft-office`, `pairing`, `perf`, `review`, `rune-ui`, `sources`, `ssh`, `terminal`, `updater`,
`usage`, `wsl`. The other entries in `plugins/` are not plugins: `types/` (`plugin.d.ts`,
`ui.d.ts`), `opencode.d.ts`, `plugin.schema.json`, `tsconfig.json`.

**Remove (11):**

```text
plugins/browser            web pages, engine download, element picker
plugins/terminal           terminal tabs, Toggle/New terminal, the + row
plugins/review             change tree, per-file diff
plugins/microsoft-office   Word/Excel/PowerPoint preview
plugins/details            the header popover: MCP servers, plugins, skills
plugins/pairing            QR pairing, remote access, keep-screen-awake
plugins/ssh                OpenCode servers over SSH
plugins/wsl                OpenCode servers in WSL distros
plugins/usage              OpenCode Go allowance, Console budgets
plugins/updater            Update pill, Settings > Updates, What's New
plugins/debug              debug bar, plugin console, heap snapshots  [release build]
```

**Keep (7):** `file` (the file viewer and the folder tree — sources and lesson artifacts),
`rune-ui` (generative UI: a reply's fenced `ui` block draws as native frames), `context`
(judgement, §1), `goal`, `btw`, `sources`, `perf` (diagnosis).

`plugins/updater`'s `[[settings_search]]` rows (`plugins/updater/plugin.toml:25-46`) are the four
"Release notes / Check for updates automatically / Install updates on quit / Check for updates"
entries in Settings search. They leave with the manifest — another reason lever **P** is worth more
than gating the pill by hand.

### 2.2 How `apps/desktop/build.rs` embeds them, and the minimal edit

`embed_js_plugins` (`apps/desktop/build.rs:121`) walks `../../plugins`, and for each directory:

```rust
let toml = dir.join("plugin.toml");   // build.rs:155
if !toml.is_file() {                  // build.rs:156-158
    continue;
}
```

It then embeds every file of that directory as `js_builtins.rs` (`:250`), precompiles each script to
portable `.psbc` bytecode, and writes five tables: `BUILTINS`, `CONTRIBUTIONS`, `SIGNALS`,
`CODE_LANGUAGES`, `HASHES` (`:126-146`), which `plugin_host::first_screen` and
`plugin_host::dormant` read to decide what a first frame needs. `plugins/<id>/locales/*.json` become
`catalog-<id>.bin` (`:172-179`) — so removing the manifest also removes that plugin's whole locale
catalog (821 JSON files under `plugins/*/locales/` today).

**Minimal edit — the manifest.** Deleting `plugins/<id>/plugin.toml` is the whole change, and it is
revertible with `git checkout`. Two cheaper-looking alternatives are worse: moving the directory out
of `plugins/` keeps its `locales/*.json` in the tree for no benefit and takes it outside the scan
root `scripts/guardrails/plugin-props.mjs` uses, and `#[cfg]`-ing the Rust side does not touch the
JS at all.

**Minimal edit — the build script**, if a skip list is preferred over deleting manifests (keeps the
plugin buildable for `--fixture` and for the opencode build):

```rust
// apps/desktop/build.rs, just above `fn embed_js_plugins` (line 121)
/// Larry Learn: built-ins a Larry build does not embed (docs/larry/PRUNE.md §2.1). A build script
/// gets the package's features as `CARGO_FEATURE_*`, never as `cfg!(feature = …)`.
fn larry_skipped(id: &str) -> bool {
    std::env::var_os("CARGO_FEATURE_LARRY").is_none()
        && matches!(id, "browser" | "terminal" | "review" | "microsoft-office" | "details"
            | "pairing" | "ssh" | "wsl" | "usage" | "updater" | "debug")
}
```

with the id checked right after it is read (`build.rs:160`):

```rust
let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
if larry_skipped(&id) { continue; }
```

`cfg!(feature = "larry")` does **not** work in a build script: Cargo does not pass the package's
features as `--cfg` when it compiles `build.rs`, so the macro reads as `false` and the skip list
would silently do nothing. `CARGO_FEATURE_LARRY` is the supported form.

### 2.3 WP-E risk 2: a saved tab whose plugin is gone

Panel tabs persist by key. `features/panels/src/tabs.rs:13-15`:

```rust
pub fn panel_key(plugin: &str, id: &str) -> String { format!("{plugin}:{id}") }
```

and `SessionSideState::to_json`/`from_json` (`features/panels/src/persist.rs:52-89`) writes
`ui.json` with `tabState.tabs.all`, `.panes`, `.selected`, `.active`, `.preview` and a `closed`
list. The keys a learner's `ui.json` can hold for the removed set:

```text
terminal:main        plugins/terminal/init.js:66
review:changes       plugins/review/init.js:12
browser:main         plugins/browser/init.js:26
```

(`microsoft-office` has no panel of its own.)

What happens today if one is left behind: nothing crashes. `plugin_host/runtime/boot.rs:181-201`
reads the keys and calls `dormant::wake(app, id, Why::Use)` for each plugin, which returns `false`
when the plugin is not in the manifest (`plugin_host/runtime/dormant.rs:285`). The tab row stays in
the strip with no body to draw — an empty side pane, and a `narrow.rs:109` lookup that resolves to
nothing.

**The fix, following the precedent already in the file.** `persist.rs:13-49` scrubs exactly this
problem for one retired key, `perf:main`, when `plugins/perf` moved out of session panels:

```rust
// features/panels/src/persist.rs:13
const LEGACY_PERF_KEY: &str = "perf:main";
fn scrub_legacy_perf(tab_state: &mut SessionTabState, visibility: &mut Visibility) { … }
```

Generalise it, called from `from_json` (`persist.rs:66`, scrub at `:70`) beside the existing call,
and filter the `closed` list the same way (`persist.rs:75-86`):

```rust
/// Tab keys of surfaces a Larry build does not embed (docs/larry/PRUNE.md §2.3): dropped on read
/// so an upgraded `ui.json` never shows a tab with nothing behind it.
const RETIRED: &[&str] = if cfg!(feature = "larry") {
    &["terminal:main", "review:changes", "browser:main"]
} else {
    &[]
};
```

and `tabs.all.retain(|k| !RETIRED.contains(&k.as_str()))`, the same `panes`/`selected`/`active`/
`preview` handling `scrub_legacy_perf` already does, plus `.filter(|c| !RETIRED.contains(&c.key))`
on `closed`. Widen the same list, do not delete the data: a learner who tries the opencode build
again gets their tabs back.

---

## 3. What must stay, and why

Deleting any of these breaks Larry, not the rebrand.

| Keep | Where | Why |
| --- | --- | --- |
| **Session timeline** | `crates/session-view`, `apps/desktop/src/session/timeline/*` | Every lesson is a session; tool rows carry `ToolCallContent::Diff` (BACKEND_SEAM §3.5) |
| **Composer, pickers, attachments** | `session/composer/*`, `shell/view/composer.rs` | The learner's only input; the pickers are where WP-D's provider and mode selection lands |
| **Permission dock, question dock (opencode's)** | `session/timeline/permission.rs`, `session/timeline/question.rs:13`, `session_view::dock` | ACP `session/request_permission` needs it; `learn_ask`'s dock replaces the *question* surface, not this one |
| **File viewer** | `plugins/file` (`plugins/file/init.js:11`), `crates/opencode-code-view`, `surfaces/code_view.rs` | `<subject>/sources/`, lesson records, `AGENTS.md` |
| **Markdown, mermaid, genui** | `crates/rune-kit` (`markdown`, `mermaid`, `math`: `apps/desktop/Cargo.toml:91`), `plugins/rune-ui`, `session/timeline/diagram.rs`, `genui/` | A skill map, a plan DAG and `learn_ask` options all arrive as generated content |
| **Sidebar / tabs shell** | `shell/tabs/*`, `shell/view/tab_strip.rs`, `features/panels`, `features/tab-groups` | Library home and the lesson panel live in this shell |
| **Settings shell** | `features/settings/src/shell.rs`, `pages/mod.rs` | Where `larry.libraryRoot` (PLAN §3) becomes a setting row |
| **Themes, i18n** | `crates/rune-theme-opencode`, `crates/opencode-i18n`, `crates/opencode-ui` | Rebrand, not removal |
| **`Jobs` queue** | `workspace/lifecycle/jobs.rs` | The app's own off-thread queue (§1 row 32) |
| **`rune_mcp` client** | `workspace/lifecycle/rune_mcp.rs`, `register_slot(&RUNE_MCP)` (`new_worktree.rs:296-300`) | The route to the `larry` MCP server |
| **Home, projects, search** | `shell/view/home/*`, `features/projects`, `workspace/search/*` | Library home sits where Home is; the subject switcher reuses the project switcher |

---

## 4. The new Larry surfaces and where each registers

The three crates are views with a host trait, not kernel `Feature`s — I read all three `lib.rs` and
`host.rs`. **None of them implements `opencode_kernel::Feature`**, so integration writes one adapter
each and registers it. Both integration and the prune want `apps/desktop/src/` to stay under 10 root
`.rs` files (`scripts/arch-check.sh`), so the adapters belong in one new domain folder, e.g.
`apps/desktop/src/larry/`.

| Surface | Crate | Exposes | Registration the integration step adds |
| --- | --- | --- | --- |
| **Library home + subject dashboard** | `features/larry-library` (`opencode-feature-larry-library`) | `LibraryHost` (10 required methods: `library`, `fingerprint`, `clock`, `state`, `state_mut`, `title_edit`, `title_edit_mut`, `intent`, `post`, `refresh`), `LibraryViewState`, `Intent` (9 variants), `page()`, `home()`, `subject()`, `overlays()`, `page_width()` — `features/larry-library/src/lib.rs:50-97`, `host.rs:20-151` | 1 `Route::Library` / `Route::Subject { slug }` variant (`shell/nav/route.rs:26-36`) and its parse; 2 a `Slot<LibraryViewState>` + `Slot<Library>` registered in the adapter's `Feature::register`; 3 the route's view arm renders `larry_library::page(self, p, view)`; 4 a sidebar row beside Home (`shell/view/sidebar.rs:345-357`); 5 `Intent::StartSession` calls `larry-acp`, `Intent::OpenSession` pushes `Route::Session`; 6 a dependency line in `apps/desktop/Cargo.toml` (`:45-69`, alphabetical: before `opencode-feature-mentions`) |
| **Lesson panel** (skill map, plan DAG, due reviews) | `features/larry-lesson` (`opencode-feature-larry-lesson`) | `LessonHost` (`lesson`, `lesson_mut`, `objective`, `panel_width`, `request`), `LessonPanelState`, `LessonEvent`, `LessonIntent` (4), `panel()`, `skillmap()`, `dag` — `lib.rs:41-48`, `host.rs:38-83` | 1 a `Slot<LessonPanelState>`; 2 a **native panel provider**: `shell/panels.rs:217-219` returns only plugin providers today (`plugin_host::panels::providers`), so the adapter appends one `PanelRegistration` with the id `larry-lesson` there, and `panel_render` (`shell/panels.rs:224-226`) draws `larry_lesson::view::panel`; 3 `LessonIntent::AskForReview` / `FocusSubskill` / `StartFinalAssessment` become composer steers (§SOCRATIC 3.4) |
| **Question dock + command bar** | `features/larry-ask` (`opencode-feature-larry-ask`) | `AskHost` (`ask`, `ask_mut`, `palette`, `submit`, `intent`, `cancel`, `retract`, `undo_window`, `spellcheck`), `Dock`, `DockEvent`, `DockIntent`, `dock()`, `keys::key` — `lib.rs:65-110`, `keys.rs:1-179` | 1 a `Slot<Dock>`; 2 the composer's face: `shell/view/composer.rs:379-381` (`composer_face` → `session_view::dock::face`) is the single hook — return `larry_ask::dock(self)` first and fall back to the existing face; 3 `submit` resolves the blocked `learn_ask` call from `larry-mcp`; 4 `keys::key` is the dock's own handler, so no `crates/opencode-ui` keymap row is needed |

Two things worth knowing before integration starts:

* `larry-ask`'s keys (`⌘/Ctrl+↵` answer, `1–9` pick, `⌘.` *Just tell me*, `⌘Z` retract, `⌥↑/↓`
  *Harder*/*Easier*, `⌘⇧P` *Show progress*, `⌘S` *Save state*, `keys.rs:1-18`) **collide** with
  `prompt.submit` (↵) and `file.open` (`⌘P`) if the dock is drawn *beside* the composer rather than
  *instead of* it. `session_view::dock` already owns that swap, which is the second reason to hang
  the dock on `composer_face`.
* `larry-lesson` and `larry-ask` are `#![forbid(unsafe_code)]` view crates with no cross-feature
  dependency, so they slot into the Tier-2 rules unchanged (`scripts/arch-check.sh`).

---

## 5. What the learner should see instead (copy)

`SOCRATIC.md` §3.4: *no flattery* — no "Great job!", no streaks, no confetti; mastery is marked
with restraint. Plain second person, no "agent", no "server", no "session" where "lesson" is meant.

### 5.1 `crates/opencode-i18n/locales/rune/en.json` — rewrites (surface kept, words changed)

F is already renaming "OpenCode" → "Larry Learn" mechanically across this file (working-tree diff:
`rune.crash.*`, `rune.storage.*`, `rune.browser.*`). The rows below are the ones a rename does not
fix, because the *concept* is a coding-agent one.

| Key | Today (line) | Proposed |
| --- | --- | --- |
| `command.quickOpen` | "Open project or session" (:2) | "Open a subject or a lesson" |
| `palette.group.projects` | "Projects" (:4) | "Subjects" |
| `palette.quickOpen.placeholder` | "Open a project or session" (:5) | "Open a subject or a lesson" |
| `rune.home.noServer.title` | "No OpenCode server found" | "The tutor isn't running" |
| `rune.home.noServer.description` | "Start OpenCode Desktop, or run:" | "Start your tutor, or run:" |
| `rune.home.noServer.remoteTitle` | "Can't reach OpenCode" | "Can't reach your tutor" |
| `rune.session.chip.subagent` | "Subagent" | "Helper" |
| `rune.session.chip.subagentOf` | "Subagent of “{{parent}}”" | "Helper for “{{parent}}”" |
| `rune.session.status.waitingSubagent` / `…Subagents` | "Waiting for subagent(s)" | "Waiting for the helper" / "Waiting for the helpers" |
| `rune.session.offlineCopy` | "Can't reach this server · showing what was loaded" | "Can't reach your tutor · showing what was saved" |
| `rune.session.slowCopy` | "This server is slow to answer · showing what was saved" | "Your tutor is slow to answer · showing what was saved" |
| `rune.session.interceptedCopy` | "The network is answering instead of this server (a sign-in page?) …" | "The network is answering instead of your tutor (a sign-in page?) · showing what was saved" |
| `rune.stop.unreachable` | "Can't reach OpenCode to stop the session" | "Can't reach your tutor to stop the lesson" |
| `rune.settings.newSession.startIn.project` | "Current project" | "Current subject" |
| `rune.settings.newSession.startIn.directoryDescription` | "…where the server was started" | "…the subject's folder" |
| `rune.settings.newSession.startIn.directoryUnknown` | "…the folder the server was started in" | "…the subject's folder" |
| `rune.settings.project.menu` | "Project" | "Subject" |
| `rune.settings.project.saveFailed` | "The project couldn't be saved." | "The subject couldn't be saved." |
| `rune.settings.timeline.row.fileLinks.*` | "…where a click on a file link in a reply takes you" | keep: "reply" is fine, it is the tutor's turn |
| `rune.jobs.readOnly` | "This window is read-only. Relaunch without --read-only to act." | keep (never shown outside a harness run) |

### 5.2 `rune/en.json` — deletions, by group (the surface is gone, so the copy goes)

> **Deferred (2026-12-06, worker PA).** Only 4 of these keys could go: `rune.review.scope`,
> `rune.settings.workspaces.active`, `rune.automations.output.prompted` and
> `rune.automations.output.subagent`. The other 239 are still named by code that half B keeps
> compiled (registrations are wrapped in `if !cfg!(feature = "larry")`, never deleted), and
> `Key::named` is a `const fn` that panics on an unknown key, so deleting their copy breaks the build.
> They go with their modules if a later pass deletes those. `rune.web.*` stays: `apps/web/index.html`
> reads it at runtime.

The file is sorted by key, so each group is a set of lines, not a block. Counts and line numbers
below were read from the working tree; `python`/`node` over the file by prefix is the reliable way to
delete them.

| Group | Prefixes / keys (count) | Lines today |
| --- | --- | --- |
| A terminal | `rune.a11y.terminal*` (3), `rune.terminal.*` (12), `rune.command.terminal.killLine` (1), `rune.settings.general.row.terminal*` (12) | 15-17, 171, 332-343, 403-414 |
| B browser | `rune.browser.*` (120), `rune.web.*` (32, web build only) | 32-151, 452-483 |
| C review / VCS | `rune.a11y.diff.*` (3), `rune.branch.*` (2), `rune.review.*` (3) | 6-8, 30-31, 271-273 |
| D office | `rune.office.*` (9) | 486-494 |
| E updater | `rune.updater.*` (2); `rune.settings.developer.*` only if the Developer page goes | 446-447 |
| F worktrees | `rune.settings.newSession.worktree.*` (7), `rune.settings.workspaces.active` | 350-356, 366 |
| G automations | `rune.automations.*` (6), `rune.home.automation.*` (2) | 24-29, 239-240 |
| H plugins / MCP / pairing / usage | `rune.plugins.*` (27) if the inspector and `details` are gone; `rune.connect.form.placeholder` | 496-522, 106 |

Keep `rune.diff.*` (12 keys, 202-213): per-edit diffs survive as `ToolCallContent::Diff`
(BACKEND_SEAM §3.5) and the timeline's tool row still draws them.

Add the new surfaces under one namespace, `larry.*`, in the same file: `larry.library.*`,
`larry.lesson.*`, `larry.ask.*`, `larry.mode.*`. One namespace keeps the coverage report readable
and tells the next worker which strings are ours.

### 5.3 The other locales, and the coverage rule

`scripts/guardrails/tables-check.mjs:212-289`:

* **Removing a key from `rune/en.json` obliges you to remove it from all 62 other `rune/*.json`.**
  A key present in a locale but absent from `en.json` is an **error** (`:270`,
  `unknown key "…" not present in …/rune/en.json`). This is the expensive half: §5.2's groups are
  about 243 of `en.json`'s 521 keys, so ~15,000 lines across 62 files. Do it with a script over the
  same prefix list, one commit per group, and run `scripts/tables-check.sh` after each.
* **Adding a key to `en.json` alone is fine.** Missing keys in a locale only move the coverage
  *summary* (`:288`: `coverage 41%-100% (median …)`), which is printed, not enforced. So the Larry
  strings land in `en.json` first and translation can follow; a proposal: ship Larry with
  `en` only, and let the coverage line fall.
* **`crates/opencode-i18n/locales/official/en.json` is not checked here** (the loop reads
  `locales/rune` only, `:215-217`). It is the official app's catalog; F edits it, WP-E does not need
  to.
* **`plugins/<id>/locales/*.json` are not checked either** — `build.rs:172-179` embeds them as
  per-plugin catalogs. Deleting an 11-plugin set deletes its catalogs, which is the cheapest i18n
  win in the whole prune: 821 files under `plugins/*/locales/` today.

---

## 6. The patch plan

Two workers, disjoint halves. **A** touches `plugins/`, `apps/desktop/build.rs` and
`crates/opencode-i18n/`; **B** touches `apps/desktop/src/`, `features/settings/`, `features/panels/`
and `crates/opencode-ui/`. Neither needs the other to compile, and A's work is invisible to B's.

### 6.1 Half A — plugins, build script, copy (~2 h, no cargo)

| # | File | Edit |
| --- | --- | --- |
| A1 | `apps/desktop/Cargo.toml:20-23` | add `larry` to `default`; declare `larry = []` with the comment from §0.3; delete `"office"` from `default` |
| A2 | `apps/desktop/build.rs:121,160` | the `larry_skipped` helper and its `continue` (§2.2), **or** skip A2 and do A3 |
| A3 | `plugins/{browser,terminal,review,microsoft-office,details,pairing,ssh,wsl,usage,updater,debug}/plugin.toml` | delete the 11 manifests. Packaging scripts do not name `plugins/` (checked `apps/desktop/scripts/package-linux.sh`), so nothing else to update |
| A4 | `crates/opencode-i18n/locales/rune/en.json` | group deletions (§5.2), then rewrites (§5.1) |
| A5 | `crates/opencode-i18n/locales/rune/*.json` (62 files) | the same deletions, scripted by prefix |
| A6 | `crates/opencode-i18n/locales/rune/en.json` | add the `larry.*` namespace for §4's surfaces |
| A7 | `scripts/guardrails/…` | nothing: `plugin-props-exceptions.txt` is comments only, `text-clip.mjs:20` skips `plugins/perf/`, which stays |

Verify: `scripts/tables-check.sh` (must report the i18n line, not an error), then
`cargo run -p opencode-desktop -- --fixture --snap` on Home and a session.

### 6.2 Half B — Rust registrations (~3 h, one build)

| # | File:line | Edit |
| --- | --- | --- |
| B1 | `apps/desktop/src/kernel.rs:98` | automations: **R** (§1 row 23) |
| B2 | `kernel.rs:99` | egg: **R** (§1 row 27) |
| B3 | `kernel.rs:102-103` | updater: **R** (§1 row 16) |
| B4 | `kernel.rs:104-107` | browser, both features: **R** (§1 row 9) |
| B5 | `kernel.rs:110` | connect: **R**, keep both slots (§1 row 14) |
| B6 | `kernel.rs:115` | free limit: **R** (§1 row 15) |
| B7 | `kernel.rs:119` | mcp: **R**, keep `register_slot(&MCP)` (§1 row 12) |
| B8 | `kernel.rs:129` | review: **R**, keep `register_slot(&REVIEW)` (§1 row 5) |
| B9 | `kernel.rs:135` | terminal: **R**, keep `register_slot(&TERMINAL)` (§1 row 2) |
| B10 | `kernel.rs:138` | workspace tools: **R** around the worktree half **only** (§1 row 7) |
| B11 | `surfaces/terminal/mod.rs:461-479,482-486` | the two overlays and the schedule |
| B12 | `surfaces/review/mod.rs:228,231-234` | `review.waker` and `review.poll` |
| B13 | `dialogs/mcp.rs:132-142,143-155,156-164` | command, the MCP overlay, the sign-in overlay |
| B14 | `dialogs/connect.rs:342-352,353-391` | command and the four overlays |
| B15 | `surfaces/updater.rs:374-404` | two schedules, `add_close` |
| B16 | `dialogs/settings/updater_fallback.rs:162-164` | the two settings rows |
| B17 | `surfaces/automations/mod.rs:222-230,231-238,239-241` | command, delete overlay, poll |
| B18 | `workspace/lifecycle/new_worktree.rs:301-320,321-329,339-345` | two commands, picker overlay, the `branch_picker` schedule |
| B19 | `shell/view/titlebar.rs:159-165` | the Automations nav button |
| B20 | `shell/view/sidebar.rs:352-357` | the Automations sidebar row |
| B21 | `shell/view/home/list.rs:18-25` | the home automation chip |
| B22 | `features/settings/src/shell.rs:27` | drop `Page::Worktrees` from the `server` vec |
| B23 | `crates/opencode-ui/src/keymap/mod.rs:307` | wrap the `mcp.toggle` row (a *listed* row) |
| B24 | `features/panels/src/persist.rs:13-49,52-89` | `RETIRED` and its scrub, beside `scrub_legacy_perf` (§2.3) |
| B25 | `features/composer-input/src/slash.rs:31` | optional: trim `ORDER` to 11 names |

Left alone on purpose: every `register_slot`, `Route::Automations`, `surfaces/mod.rs:1-12`,
`exports.rs:71-73`, `order.rs`, `stories/order.rs`, `cursor-allow.txt`. No `#[cfg]` on a module means
no dead code, no stale `cursor-allow.txt` line (it is keyed by path and count,
`scripts/guardrails/cursor-allow.mjs`), and no `file-size` shift above the cap.

Verify: `scripts/guardrails.sh` (must exit 0), `scripts/clippy.sh` (both feature sets), then
`--fixture --snap` of a session (no Terminal row in `+`, no Review tab, no browser row), Home (no
Automations chip), Settings (no Worktrees; the MCP dialog never opens), and `⌘K` (`no mcp.toggle`,
`no provider.connect`, `no automations.open`).

### 6.3 Order

1. A1 (the flag) — B needs it to compile the Larry side at all.
2. B8, B9, B11, B12 (Review and Terminal) — the two biggest panels, and the two whose slots are read
   the most, so the pattern gets proven on them.
3. B5, B13, B14 (MCP and connect) — the entangled pair; read §1 rows 12 and 14 again first.
4. B1, B17-B21 (Automations: the feature plus three nav sites).
5. B3, B15, B16, B4 (Updater, then Browser).
6. B10, B18 (Worktrees), B22, B23, B24.
7. A3, A2 (plugins) — independent of everything above; can run in parallel from the start.
8. A4-A6 (i18n) last, when the surface list is final.

---

## 7. Decisions I made, what I could not verify, and what looks mid-edit

**Decisions.**

1. **`if !cfg!(feature = "larry") { … }` over `#[cfg(not(feature = "larry"))]`** for every
   contribution, because `#[cfg]` on the `Feature` struct makes it unreachable and
   `scripts/clippy.sh` compiles with `-D warnings` (§0.3). This deviates from BACKEND_SEAM §4's
   "wrap the `b.with_feature(...)` lines in `#[cfg(feature = "larry")]`" — that line, taken
   literally, is a panic at the first `slots.get(&REVIEW)` and a `dead_code` error, so I recommend
   the inverted form the task asked for.
2. **Slot registration never moves.** `StateSlots::get` panics on an unregistered slot
   (`crates/opencode-kernel/src/slots.rs:93-97`), and `REVIEW` alone is read in 80 places.
3. **`larry` joins `default`.** That keeps `--no-default-features --features knobs`
   (`scripts/clippy.sh:3-6`) and `apps/web` (`Cargo.toml:18`) compiling the opencode-rune side,
   which is the regression net for the whole prune.
4. **No directory is deleted in this plan except the 11 `plugin.toml` files.** Deleting Rust modules
   would force edits to `cursor-allow.txt` (path + count keyed), `stories/order.rs`, `order.rs` and
   more than 150 call sites; gating keeps the diff one file per surface.
5. **`plugins/details`, `pairing`, `ssh`, `wsl`, `usage`, `updater`, `debug` go** even though the
   task's list named only some of them: each advertises a coding-agent concept, and each is a
   settings page or a header popover a learner would open.

**Not verified (no cargo on this machine, by instruction).**

* That every wrapped command's `order::` constant still counts as "used" — I read
  `tables-check.mjs:203-207` and `stripRust` and I am confident, but the checker itself has not run.
* That `.above(crate::mcp::SIGN_IN_OVERLAY_ID)` (`plugin_host/feature.rs:327`) and
  `.after_key(crate::connect::OVERLAY_ID)` (`dialogs/mcp.rs:152`) tolerate an *unregistered* overlay
  id in the ordering map. If they panic, those two ordering lines move inside the same gate.
* That no `--snap` diff regresses when the Terminal and Review *slots* still exist but their panels
  do not: the strip reads `ui.json`, which is §2.3's scrub.
* Whether `plugins/context`'s Context tab shows the pedagogy preamble verbatim once `larry-pedagogy`
  writes it — I did not read the preamble assembly.

**Mid-edit, as of this audit.**

* `git status` shows 61 modified files uncommitted and the three `features/larry-*` crates
  untracked — F and the other workers are editing in place. A temp file
  (`.lib.rs.vg8lb91v.tmp`) sits beside `crates/larry-library/src/lib.rs`: that crate is being
  written right now.
* F has already rebranded part of `crates/opencode-i18n/locales/rune/en.json` ("OpenCode" → "Larry
  Learn") and turned telemetry off by default
  (`crates/opencode-platform/src/telemetry.rs:59-67`). The updater is **still registered**
  (`kernel.rs:102-103`) and still ships, with its copy renamed — so §1 row 16 is live work, not a
  no-op.
* `apps/desktop/src/surfaces/updater.rs`, `dialogs/settings/updater_fallback.rs`,
  `shell/view/settings_window.rs`, `workspace/lifecycle/launch/*` and `plugin_host/native/browser/*`
  are all modified in the working tree, so the line numbers for rows 16 and 24, and the two updater
  settings rows, can move under F. The `kernel.rs` lines (98-144) matched BACKEND_SEAM §5's numbers exactly today,
  which is the best sign the file is stable.
