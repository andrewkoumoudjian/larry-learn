# Building Larry Learn (Linux)

Larry Learn is `anomalyco/opencode-rune@a997e30` copied wholesale and rebranded. This page is the
Linux build, the headless render loop, the upstream endpoints this fork silences, and the pitfalls
that cost time on the first build. It was written from a real build on Arch Linux (x86_64, 4 cores,
15 GB RAM) in a checkout of this repo.

Everything here writes inside the repository (`target/`) or the user cache
(`~/.cache/seer/ghostty-vt/`). **Never use `/tmp`**: on this machine it is a nearly full tmpfs.

---

## 1. Prerequisites

### Rust

`rust-toolchain.toml` pins **1.99.1** (Cargo 1.99 is the first that lets a workspace member set
`default-features = false` on a workspace dependency). `rustup` installs it on the first cargo
command in the checkout; check it first:

```sh
cd larry-learn   # the repo root
rustc --version    # rustc 1.99.1
cargo --version    # cargo 1.99.1
rustup show active-toolchain   # 1.99.1-x86_64-unknown-linux-gnu (active)
```

If the toolchain is missing:

```sh
rustup toolchain install 1.99.1 --component clippy --component rustfmt --profile minimal
```

### System packages

Nothing was missing. The compile needs no `-dev` headers: Rune loads its window libraries with
`dlopen` at runtime. What is installed and what a *windowed* run wants (Arch):

```sh
# already present on the build machine; listed here for a fresh one
sudo pacman -S --needed libxkbcommon wayland mesa vulkan-icd-loader
```

Present versions on the build machine: `libxkbcommon 1.13.2-1`, `wayland 1.26.0-1`,
`mesa 1:26.1.8-1`, `vulkan-icd-loader 1.4.357.0-1` (Intel ICDs under
`/usr/share/vulkan/icd.d/`). Headless `--snap` runs need none of them.

Two tools the build fetches for itself, not from pacman:

| Tool | Where it comes from | Why |
| --- | --- | --- |
| **Zig 0.17.0** | `crates/terminal/build.rs` downloads the pinned `ziglang.org` archive (SHA-256 checked) into `~/.cache/seer/ghostty-vt/zig-x86_64-linux-0.17.0/` | `crates/terminal` builds `libghostty-vt.a` from Ghostty's source |
| **bun** or **node** | `~/.bun/bin/bun`, or `node` ≥ 18 | `scripts/guardrails.sh` and the packaging scripts' JS steps |

A system `pacman -S zig` is **not** used: the build pins its own 0.17.0 so the terminal core is
reproducible. Zig is only needed until `libghostty-vt.a` is cached (§3).

### Disk and memory

The `dev-fast` build wants ~8 GB in `target/` and ~2–4 GB of RAM at peak. The Ghostty source build
adds ~1 GB under `target/ghostty-build/` while it runs (deletable afterwards). Check before you
start, and stop if `/home` drops below 5 GB:

```sh
df -h /home
```

---

## 2. Build

Exactly what `scripts/dev-fast.sh` compiles, without the `cargo run`:

```sh
cd larry-learn   # the repo root
nice -n 19 cargo build -p opencode-desktop --profile dev-fast --no-default-features --features knobs
```

- `--profile dev-fast` — `inherits = "dev"` with `debug = 0` and `codegen-units = 64`: no DWARF, so
  the link is fast and the tree stays small. See `docs/fast-builds.md`.
- `--no-default-features --features knobs` — drops `office` (Vello + BetterOffice + ~6 MB of font
  packs) and `stories` (the storybook modules under `apps/desktop/src/stories/{composer,shell,timeline}/`).
- `nice -n 19` because the machine is shared with the other workers of the swarm (`PLAN.md` §5).
- **The binary lands in `target/dev-fast/opencode-desktop`**, not `target/debug/`: a custom profile
  gets its own directory.

Measured on the build machine (Arch x86_64, 4 cores, 15 GB, other workers' builds competing):

| | |
| --- | --- |
| Dependencies, cold `target/` (381 crates to `terminal`) | **4361 s (73 min)**, then the Zig cap (§3) |
| Ghostty VT archive, once, uncapped (§3) | **1510 s (25 min)** |
| Remaining crates + `opencode-desktop` + link | **1017 s (17 min)** |
| Incremental: one file in `launch/mod.rs`, relink included | **264 s (4 min 22 s)** |
| After the WP-A seam landed in `opencode-kit` (`Server` delegates to `Arc<dyn Backend>`, `WireKind::Unsupported`) | **208 s (3 min 28 s)** |
| With the new-session mark (`larry_mark.rs`) and everything above, into a target dir seeded from `target/dev-fast` (§2.1) | **678 s (11 min 18 s)**, exit 0, one warning in `opencode-desktop` |
| Waiting for the build-directory lock while five other workers' desktop builds queued ahead | **79 min**, then that run failed on their stale manifests (§2.1) |
| `target/dev-fast` | **6.4 GB**; the binary itself 288 MB |
| Whole `target/` (this worker's target dir plus every other worker's) | 24 GB |
| `/home` free, before → after | 26 GB → 38 GB (other workers freed space meanwhile; this build never went below 5 GB) |
| Jobs | `-j4` (cargo's default on 4 cores) |

So an empty checkout is a ~2 h first build on this machine, ~1 h 45 m of it dependencies and the
Ghostty archive; after that a UI edit is a 4-minute relink.

A run that fails at `crates/terminal` is the one pitfall worth reading before you start (§8.1).

### 2.1 When someone else is building (the target-dir lock)

`target/` is one shared directory, and cargo takes one lock per target dir: a second
`cargo build` in another shell prints `Blocking waiting for file lock on build directory` and does
nothing until the first finishes. During this task five desktop builds from other agents sat in that
queue at once, and one run waited 79 minutes for the lock only to fail afterwards on manifests that
had been edited while it waited (cargo parses the workspace's `Cargo.toml` files at start: a
dependency added to `crates/larry-mcp/Cargo.toml` mid-wait makes the build report
`use of unresolved module or unlinked crate`, and a half-edited `crates/larry-backend/src/agent.rs`
reported duplicate imports). Check `pgrep -a cargo` before you blame your own change.

If you cannot wait, give yourself a target dir of your own without paying for a cold build: `target/`
is on btrfs, so a reflink copy of the profile directory is instant and costs no disk, and cargo finds
every dependency fresh in it because fingerprints name sources, not the target dir:

```sh
mkdir -p target/verify
cp -a --reflink=auto target/dev-fast target/verify/dev-fast
CARGO_TARGET_DIR=$PWD/target/verify nice -n 19 cargo build -p opencode-desktop --profile dev-fast --no-default-features --features knobs
# binary: target/verify/dev-fast/opencode-desktop ; give the shot script B= to use it
B=./target/verify/dev-fast/opencode-desktop bash target/render-shots.sh
```

`cp -a` of the same 13 GB took 27 s and `df` did not move. Compiling this crate against the seeded
copy then took 11 minutes, most of it crates whose sources had changed since the copy's snapshot.
The copy is a way out of the queue, not a replacement: the default `target/dev-fast` stays the
directory the packaging scripts and everyone else read.

---

## 3. The Ghostty VT static lib (the build's one real trap)

`crates/terminal/build.rs` builds `libghostty-vt.a` from Ghostty `v1.4.0` (`83fb95624b`) with a
pinned Zig, then publishes it into an archive cache. It caps that `zig build` at
**`ZIG_BUILD_TIMEOUT = 600 s`** and, so that two builds cannot collide, it does the compile in a
throwaway `--cache-dir` — so a timeout throws that work away and the next attempt starts the compile
again from zero. On four saturated cores the ReleaseFast build of Ghostty plus its `translate-c`
packages takes longer than 600 s and the whole cargo build fails with:

```text
error: failed to run custom build command for `terminal v0.0.1 (…/crates/terminal)`
  terminal build: `zig build -Demit-lib-vt=true` timed out after 600.7s (limit 600s)
```

Two ways past it. The first is to build the archive once, uncapped, and put it where the build
script looks — these are the commands `crates/terminal/build.rs` would have run, with no timeout:

```sh
CACHE=${GHOSTTY_VT_CACHE_DIR:-$HOME/.cache/seer/ghostty-vt}
ZIG=$CACHE/zig-x86_64-linux-0.17.0/zig          # bootstrapped by the first, failed build
W=$PWD/target/ghostty-build   # never /tmp
mkdir -p "$W" && cd "$W"

# Ghostty v1.4.0 source (32 MiB cap, SHA-256 checked by build.rs)
curl -fL --retry 3 -o libghostty-vt-source.tar.gz \
  https://tip.files.ghostty.org/83fb95624b0439ee660c2679b43b38c8b63769cd/libghostty-vt-source.tar.gz
echo "ed57ae9b95581c88f2614e976c1d3f146c02d443a3c26139200eb9de6e645eb4  libghostty-vt-source.tar.gz" | sha256sum -c
mkdir -p tree && tar xzf libghostty-vt-source.tar.gz -C tree --strip-components=0  # build.zig at tree/

# the same Zig, same flags, no 600 s cap
export ZIG_GLOBAL_CACHE_DIR=$CACHE/zig-pkg-cache
cd tree && nice -n 19 "$ZIG" build \
  -Demit-lib-vt=true -Doptimize=ReleaseFast -Dsimd=true \
  -Dtarget=x86_64-linux-gnu -Dcpu=baseline \
  -Dversion-string=1.4.0-main+83fb956 -Dapp-runtime=none \
  -Demit-xcframework=false -Demit-themes=false \
  --prefix "$W/out" --cache-dir "$W/zig-cache"

# publish it where crates/terminal/build.rs looks first
KEY=ghostty-83fb95624b04-x86_64-unknown-linux-gnu-releasefast
mkdir -p "$CACHE/$KEY" && cp "$W/out/lib/libghostty-vt.a" "$CACHE/$KEY/"
```

(`target/build-ghostty-vt.sh` in this session's `target/` is exactly that, as a script; `target/` is
not tracked, which is why the commands are here.)

The second way is to point the build at an archive you already have:

```sh
GHOSTTY_VT_LIB=/path/to/libghostty-vt.a nice -n 19 cargo build -p opencode-desktop \
  --profile dev-fast --no-default-features --features knobs
```

The cache path the build script checks (and the one worth remembering):

```text
~/.cache/seer/ghostty-vt/ghostty-83fb95624b04-x86_64-unknown-linux-gnu-releasefast/libghostty-vt.a
```

with `GHOSTTY_VT_CACHE_DIR` to move the root, `ZIG=/path/to/zig` to pick the compiler,
`GHOSTTY_SOURCE_DIR` to build from a local Ghostty checkout, and `GHOSTTY_ZIG_SYSTEM_DIR` to feed
Zig `--system` instead of fetching packages. Once the archive is cached, the build links it with
zero Zig invocations and zero downloads.

---

## 4. Headless render loop

Debug builds carry Rune's headless CLI (`--fixture`, `--scene`, `--snap`, `--tree`,
`--list-scenes`, `--settle`, `--size`, `--script`). It uses the real renderer and layout engine on a
deterministic virtual clock and needs **no display server**.

```sh
cd larry-learn   # the repo root
mkdir -p target/larry-shots
B=target/dev-fast/opencode-desktop

# what scenes this build knows
$B --list-scenes

# render the bundled fixture offline, to PNG
$B --fixture apps/desktop/assets/fixture.json --scene session --snap target/larry-shots/session.png
```

The four shots this build produced (add the `env -u LD_LIBRARY_PATH …` prefix from below to each):

| Shot | Scene | What it shows |
| --- | --- | --- |
| `target/larry-shots/session.png` | `session` | the fixture's timeline, tool block and answered questions |
| `target/larry-shots/home.png` | `home` | Home across servers |
| `target/larry-shots/new-session.png` | `draft` | the new-session page: the shaded cat mark (§9) where the wordmark was |
| `target/larry-shots/settings-about.png` | `settings-about` | About: the new description, the mark it still draws |
| `target/larry-shots/{session,home,new-session}.tree.json` | `session`, `home`, `draft` | the element tree of each: `title: "Larry Learn"`, the keys and the `role`/`label` of every accessible node |

Add `--settle` when a scene animates in, and `--size 1440x900` (or `--scale 2`) to pin the panel
size and the pixel density. Every shot is deterministic: the same command gives the same file.

The scenes this checkout knows (`--list-scenes`): `home`, `no-server`, `session`, `streaming`,
`busy`, `queue*`, `draft`, `settings*` (every settings page, including `settings-about`),
`question*`, `sidebar-closed`, `layout-side-tabs`, `tab-overflow`, `status`, `tab-badges`, `demo`,
and the dialog scenes (`connect-*`, `chatgpt-*`, …).

**The one thing that stops a `--snap` run here** is the GPU, not the display server: wgpu finds no
adapter while the harness's `LD_LIBRARY_PATH` shadows the system C++ runtime, and the run exits `2`
with `no GPU adapter: … vulkan drivers/libraries could not be loaded` before writing anything. Pin
the ICD and drop the shadowed paths:

```sh
env -u LD_LIBRARY_PATH -u LD_PRELOAD VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/intel_icd.json \
  target/dev-fast/opencode-desktop --fixture apps/desktop/assets/fixture.json --scene session \
  --snap target/larry-shots/session.png
```

A good run ends with `rune: 1 frames at 60 fps, gpu init … first frame …` and writes the PNG.
`RUNE_A11Y_WARN=0` silences the debug-only "focusable text field has no name" warnings; the tree
still records them under `.warnings`.

## 5. Element tree dump

The same run can write the element tree instead of (or as well as) pixels: elements, laid-out and
drawn rects, styles, and the accessibility tree.

```sh
$B --fixture apps/desktop/assets/fixture.json --scene session --tree target/larry-shots/session.tree.json
```

`jq 'keys' target/larry-shots/session.tree.json` gives the shape: `.title` (the window title — a
quick check of the rebrand, `"Larry Learn"`), `.viewport`, `.scale`, `.dark_system`,
`.reduced_motion`, `.elements` (519 nodes for the session fixture, each with `path`, `role`, `rect`,
`fill`, `radius`, `focusable`, `key`), `.accessibility` (`role`/`name`/`bounds`/`children`) and
`.warnings`. `--window KEY` selects a secondary window or overlay first (`--list-windows` lists
them), which is how a dialog's tree is dumped.

---

## 6. Upstream endpoints

`grep -rn "anoma\.ly\|opencode\.ai" --include='*.rs' --include='*.js' --include='*.sh' apps crates features plugins scripts`
plus `crates/otlp-lite` and `telemetry` is the whole inventory. Each site is one of three things:
**disabled here**, **provider-facing** (the opencode agent, its Console and its docs — Larry runs
any ACP agent, so these are not ours to rename), or **build/CI-time** (never runs in the app).

### Disabled (each site is commented `// Larry Learn: disabled upstream endpoint`)

| Site | Was | Now |
| --- | --- | --- |
| `crates/opencode-platform/src/telemetry.rs` `enabled()` | OTLP/HTTP export **on by default** to Motel on `127.0.0.1:27686` | off unless a run sets `OPENCODE_RUNE_OTEL=1`; `=0` still forces it off |
| `features/updater/src/protocol.rs` `DEFAULT_SERVICE_URL` | `https://anoma.ly/release` | `""` |
| `features/updater/src/feed.rs` `local_feed_only()` | — | new: true only for a debug run's loopback `OPENCODE_RUNE_UPDATE_FEED` |
| `features/updater/src/platform.rs` `make()` | built a `mac`/`windows`/`linux` updater | returns `None` unless a loopback feed is configured: no check, no download, no install |
| `crates/browser-pane/src/source.rs` `RELEASE_SOURCE` | `https://anoma.ly/release/opencode-rune/browser-engine/stable.json` | `""` → `configured() == false`, `Fault::NotPublished`, the pane says the browser is unavailable |
| `features/office/src/engine/source.rs` `RELEASE_SOURCE` | `https://anoma.ly/release/opencode-rune/office-engine/stable.json` | `""` → same, no office engine is ever downloaded |
| `plugins/updater/whatsnew.js` `CHANGELOG_URL` | `https://opencode.ai/changelog.json` | `""` |
| `plugins/updater/init.js` the `load` effect | fetched the changelog | returns at once when there is no URL: the notes settle unseen |

Those last two rows describe the tree as it was committed. `plugins/` is upstream's example
collection and another worker has since removed it from the working tree (731 deletions, 729 of them
under `plugins/`), so in a tree that carries that change there is no `plugins/updater` at all: the
What's New notes have nothing to load them. Nothing in the app compiles those files in — they are
read from disk — so a missing `plugins/updater` changes no build.

What still works: a **local** development feed. `OPENCODE_RUNE_UPDATE_FEED=http://127.0.0.1:PORT`
(debug builds only) and `OPENCODE_BROWSER_ENGINE_SOURCE` / `OPENCODE_OFFICE_ENGINE_SOURCE` pointing
at a `file:` or loopback index still exercise the code paths, because they never touch Anomaly.

### Left alone, with why

| Site | Why |
| --- | --- |
| `crates/hex-client/src/install.rs` `DOWNLOAD = https://anoma.ly/hex/` | the Hex dictation helper, fetched only when a learner sets dictation up |
| `features/tips/src/queue.rs` `https://anoma.ly/hex/?…` | a tip's link: a click, not a background request |
| `features/updater/src/windows.rs` `EXPECTED_PUBLISHER` | an Authenticode *trust* string; with no feed it is never consulted |
| `crates/browser-pane/src/source.rs` / `features/office/src/engine/source.rs` `DEV_TRUST` publisher strings | trust rules, not endpoints; no source means no download |
| `crates/win-install/src/win/receipt.rs` doc comment | documentation of the upstream feed |
| `apps/desktop/src/stories/shell/side.rs` | story data for a failed-engine card |
| `https://opencode.ai/console…`, `/go`, `/docs`, `/desktop-feedback`, `CONSOLE_URL` (`crates/opencode-kit`, `features/connect`, `session/composer/free_limit.rs`, help and settings menus, `features/settings` pages) | the opencode **provider**: signing in, budgets, its docs. Larry talks ACP to whichever agent the learner has |
| `plugins/ssh/command.js` npm registry, `plugins/wsl/runtime.js` `raw.githubusercontent.com` install script | user-initiated: installing the CLI on a remote host, setting up WSL |
| `apps/desktop/scripts/package-linux.sh` GitHub `AppImage/type2-runtime`, `scripts/fetch-cli.mjs` | **packaging** time, and only when a package is built (`OPENCODE_RUNE_BUNDLE_CLI=0` skips the CLI download) |
| `crates/terminal/build.rs`: `ziglang.org` + mirrors, `tip.files.ghostty.org`, Zig's package fetches from `github.com`/`codeberg.org` | **build** time, SHA-256 pinned; cached in `~/.cache/seer/ghostty-vt/` |
| `.github/release/*`, `.github/workflows/release.yml` | upstream CI, never runs here |

Runtime traffic that remains, all of it deliberate: the ACP agent subprocess's own network use, and
whatever URLs a learner clicks.

---

## 7. The rebrand, file by file

| File | Change |
| --- | --- |
| `apps/desktop/src/workspace/lifecycle/launch/boot.rs` | `PRODUCT_NAME = "Larry Learn"`, `PRODUCT_ID = "dev.larrylearn.app"`; `window_title()` returns the name; `--version` prints `larry-learn <version> (<channel>)`; `rune::set_app_id(PRODUCT_ID)` |
| `apps/desktop/src/workspace/lifecycle/launch/mod.rs` | re-exports `PRODUCT_NAME`, `PRODUCT_ID` |
| `apps/desktop/src/shell/view/draft.rs` | `wordmark()` now returns `larry_mark::mark(p, width)`: OpenCode's 234×42 block logo is replaced by the app's cat reading a book, drawn as a hand-laid cell grid (§9), centred in the logo's box in the wordmark's own stem ink at five steps of it (dark panel 0.26 to 0.74 of the stem, light 0.88 to 0.30). The logo's Easter egg stays compiled but nothing carries its grip |
| `apps/desktop/src/shell/view/settings_window.rs` | the popped-out Settings title is `Settings · Larry Learn` |
| `apps/desktop/src/plugin_host/services/diag.rs`, `plugin_host/aux_windows/host.rs`, `workspace/system/export_logs.rs` | exported manifest/aux-window/manifest names use `PRODUCT_NAME` |
| `apps/desktop/src/shell/perf/export.rs` | the perf export's `app` id is `larry-learn` |
| `apps/desktop/src/plugin_host/native/browser.rs`, `…/browser/web.rs`, `…/browser/github_pr.rs`, `apps/desktop/src/surfaces/browser/rpc/exec/profile.rs` | "in Larry Learn" browser messages, `User-Agent: Larry Learn` |
| `apps/desktop/src/session/timeline/genui/skill.rs` | the `rune-ui` skill text names Larry Learn |
| `apps/desktop/src/workspace/system/install.rs` | the Windows uninstall copy |
| `apps/desktop/src/workspace/system/errors.rs` | the one arm the WP-A seam needs: `WireKind::Unsupported` → "This backend doesn't answer that." — a quiet typed answer, since the surface behind a path no backend answers is hidden |
| `apps/desktop/src/dialogs/settings/updater_fallback.rs`, `apps/desktop/src/surfaces/updater.rs` | the updater's fallback strings |
| `apps/desktop/src/main.rs`, `apps/desktop/README.md` | docs |
| `apps/desktop/scripts/package-linux.sh` | AppImage stem `Larry-Learn-…`, `/usr/bin/larry-learn`, `dev.larrylearn.app.desktop`, `Icon`/`StartupWMClass=dev.larrylearn.app`, hicolor `dev.larrylearn.app.png`, docs and AppArmor profile `larry-learn`, `.deb`/`.rpm` `larry-learn`, `Maintainer: Larry Learn <noreply@larrylearn.dev>`, and the script's own post-build assertions updated to match |
| `features/updater/src/linux.rs` | `PACKAGE = "larry-learn"`, `PACKAGED_EXE = "/usr/bin/larry-learn"` |
| `crates/opencode-i18n/locales/official/en.json`, `…/rune/en.json` | 62 user-visible values say Larry Learn; **keys are untouched** (42 official + 20 rune) |
| `apps/desktop/assets/icon/build.py`, `assets/icon/*`, `assets/icon.ico`, `assets/icon.icns`, `apps/web/pwa/icons/*` | every app icon regenerated from `docs/larry/brand/larry-icon-source.png` (§9) |
| `apps/desktop/scripts/build-app.sh` | `Larry Learn.app`, `CFBundleName`/`CFBundleDisplayName` = Larry Learn, `CFBundleIdentifier` = `dev.larrylearn.app`, the five TCC usage strings and the copyright, `LSApplicationCategoryType = public.app-category.education`, and **the `--version` assertion now expects `larry-learn <version> (<channel>)`** (both places it checks) |
| `apps/desktop/scripts/{bundle,dev,validate-app,smoke-app}.sh` | the dev bundle (`Larry Learn.app`, id `dev.larrylearn.app.dev`), the dev build stamp path, the signed-bundle validator's expected name/id and its `--version` assertion, and the smoke test's copy |
| `apps/installer/scripts/package.ps1` | `Larry-Learn-<version>-windows-<arch>{,.zip,.tar.zst,-setup.exe}` stems, `OPENCODE_RUNE_WINDOW_TITLE`/`BUNDLE_ID` doc defaults, and the `--version` assertion (`larry-learn …`) |
| `apps/web/index.html`, `apps/web/pwa/manifest.webmanifest` | the PWA's `name`/`short_name`, the page title and `apple-mobile-web-app-title` are Larry Learn |

Deliberately **not** renamed yet (they are crate names, module paths or another product's identity):

- crates, Rust modules and the `opencode-desktop` cargo package/binary (§"not yet" in the brief);
- the URL scheme `opencode-rune-*` — it is derived from `win_install::Product::from_build`, so the
  desktop file and the binary would disagree if only one changed;
- the Windows AppUserModelID family `anomaly.opencode-rune` and the data folders
  (`rune-opencode`, `rune-opencode.debug`) — renaming them throws away every existing profile;
- `share/opencode-rune/` (where the bundled opencode CLI lives) and the shared engine folder
  `co.anomaly.opencode/` — both belong to the opencode binary inside them;
- the About page's drawn block wordmark and the Anomaly legal/brush marks
  (`features/settings/src/pages/about.rs`, `apps/desktop/assets/about/*`) — `features/` is not this
  worker's to rewrite;
- `settings.about.website` (`www.opencode.ai`), `settings.about.trademark` (OpenCode is Anomaly's
  registered mark: the notice stays true) and `desktop.menu.documentation` (its link goes to
  `opencode.ai/docs`);
- other locales: only `en.json` in each layer is rewritten, so a translated UI still says the old
  name until it is translated again.

---

## 8. Pitfalls

1. **The 600 s Zig cap** (§3). This is the one failure that looks like a broken checkout. It is not:
   it is a timeout under load. Build the archive once.
2. **`target/dev-fast`, not `target/debug`.** `cargo run --profile dev-fast` prints the path.
3. **Never `/tmp`.** It is a nearly full tmpfs on this machine; `cargo`, `zig` and the packaging
   scripts all get pointed at `target/` and `~/.cache/`.
4. **`pacman` breaks in a harness shell**: `pacman: …/libstdc++.so.6: version 'GLIBCXX_3.4.30' not found`
   because `LD_LIBRARY_PATH` points at a bundled C++ runtime. Use
   `env -u LD_LIBRARY_PATH -u LD_PRELOAD pacman -Q …`.
5. **`--fixture` ignores your settings.** A fixture run loads `Default::default()`, not
   `~/.config/…`, which is why the shots are reproducible.
6. **The checkout is shared.** Other workers edit `crates/larry-*` and `crates/opencode-kit` while
   you build; a desktop build compiles their code. Prefer `nice -n 19`, and re-run rather than
   chasing a failure in a file you do not own.
7. **No tests.** This repo has none by policy (`AGENTS.md`): verify by building and rendering.
8. **`scripts/guardrails.sh` needs bun or node**, and its `tables-check.sh` step runs
   `cargo run -q -p opencode-plugin-spec -- --check` — the one step that starts a compiler.
   `OPENCODE_GUARDRAILS_NO_CARGO=1` skips it (and says so).
9. **`--snap` needs a Vulkan adapter, not an X server** (§4): pin `VK_ICD_FILENAMES` and unset the
   inherited `LD_LIBRARY_PATH`, or the run dies before the first frame.
10. **`--version` is the product's**: `target/dev-fast/opencode-desktop --version` prints
   `larry-learn <version> (<channel>)`, which is exactly what `apps/desktop/scripts/package-linux.sh`
   asserts before it builds a package.

---

## 9. Icons

One source, `docs/larry/brand/larry-icon-source.png`, and one generator:

```sh
nice -n 19 python3 apps/desktop/assets/icon/build.py
```

It writes `assets/icon/art-512.png` (full bleed), `assets/icon/icon-1024.png` (Apple's 824/1024
grid with a soft shadow), `assets/icon/linux/{16,22,24,32,48,64,128,256}.png`, a 10-size
`assets/icon.ico` (BMP DIBs below 256, PNG at 256) and an 11-slot `assets/icon.icns` written in
Python (PNG payloads, so no macOS `iconutil` is needed), then `apps/web/pwa/icons/*` — full-bleed
`favicon-32/96`, `icon-192/512`, and opaque `apple-touch-icon` and `maskable-192/512` that cut the
plate's interior into the 80 % safe zone on the plate's own background colour.

Resampling is pixel-art aware: `NEAREST` from 48 px up, `BOX` (area) at 16–32 px where a point
sample would alias the cat's ears into noise. The plate's baked drop shadow is cropped away at the
plate's edge (`PLATE = (130, 120, 1105, 1142)` in the source) so no icon carries a grey band; the
macOS icon gets a real shadow from the same grid Apple's own icons use.

### The mark in the app

The same cat stands where the new-session page used to draw a text wordmark, and the Library home
draws it above its page. It is not an image at runtime: `crates/opencode-ui/src/larry_mark.rs` holds
a 25 × 24 grid of shade cells (one character per cell, `1` the darkest fur to `5` the pages) and
`mark()` paints each run of one shade as a single rect, so it needs no asset, decodes nothing at
startup and stays crisp at any window size.

The grid is drawn by hand, not sampled from the icon. The icon is a shaded render with no lattice of
its own — the autocorrelation of its edge profiles has no period, its silhouette's stair-steps run
from 3 to 50 source pixels, and the reconstruction error of a block average rises monotonically with
block size — so reading it automatically at 25 cells gives a smudge, however carefully the plate and
the pages are separated. The icon is the reference; the grid is the drawing: two ear triangles 12
cells apart, a rounded head, a lit rim one cell down the left side, two-cell eye slits on the head's
axis, a one-cell muzzle, and below it an open book whose pages rise at their outer corners, split by
a one-cell gutter, over a page-edge line and a two-cell cover.

The five levels are steps of the wordmark's own stem ink, and the order turns over with the
appearance, because the ink is one colour and the panel is not: on the dark panel the fur takes the
least of it and the pages the most (`DARK`, 0.26 / 0.34 / 0.44 / 0.58 / 0.74 of the stem), on the
light panel the fur takes the most (`LIGHT`, 0.88 / 0.72 / 0.55 / 0.38 / 0.30). Either way the mark
is a dark cat on light pages, quiet enough to sit behind the composer and still legible at a glance.
Regenerate the Rust from the grid the script holds:

```sh
npm install --prefix target/brand pngjs && node scripts/brand/mark.mjs
node scripts/brand/mark.mjs --preview   # also writes target/larry-shots/mark-vs-icon.png
```

`--preview` puts the icon at the mark's size beside the drawing in both appearances, so the read can
be judged without a build. `--dump` prints the grid and the shade histogram and writes nothing.
`target/larry-shots/new-session.png` (`--scene draft`) is the headless proof that it lands where the
wordmark was.

---

## 10. What this build was verified by

| Check | Result |
| --- | --- |
| `cargo build -p opencode-desktop --profile dev-fast --no-default-features --features knobs` | exit 0, `Finished dev-fast profile [unoptimized] target(s) in 11m 18s`, one warning in `opencode-desktop` (§2.1: run into a reflinked `target/verify` while other workers held the shared lock) |
| `opencode-desktop --version` | `larry-learn 0.0.1 (local)` |
| `--list-scenes` | 152 scenes, including `session`, `home`, `draft`, `settings-about` |
| `--scene session --snap …`, `--scene home --snap …`, `--scene draft --snap …`, `--scene settings-about --snap …` | four PNGs, `rc=0`, GPU init ~0.5 s, first frame ~0.77 s |
| `--scene session --tree …`, `--scene home --tree …`, `--scene draft --tree …` | `"title": "Larry Learn"`, `warnings: []`; the draft tree carries the mark as `role: "img"`, `label: "Larry Learn"` at `draft-content/wordmark-row` |
| `scripts/guardrails.sh` | `guardrails: 11/12 passed, failed: arch-check (51.3s)`; the passes: `tables check: ok`, `net trust: errors: 0`, `cursor allow-list: 84 entries, 97 calls, errors: 0`, `dialog size: errors: 0`, `folder shape: … errors: 0`, `text clip: errors: 0`, `external open: errors: 0`, `plugin props: … 0 error(s)`, `file size: over 800: 29, over 1500: 0` |

`arch-check` reads the **git index** and then opens each tracked file, so it fails on any worker's
uncommitted deletion until that deletion is committed. It failed here on the `plugins/` removal
(`ENOENT: plugins/browser/address.js`, 729 tracked files gone from the working tree) and, earlier in
the same session, on `crates/larry-backend/src/translate.rs` being replaced by `translate/`. Neither
is in this task's paths; it passes again once that change is committed.

---

## 11. Release identity (what the pipeline reads out of `apps/**`)

`docs/larry/RELEASING.md` owns the pipeline; these are the names its `env:` block and its scripts
get from this side. `.github/**` and `scripts/release/**` are the pipeline's, not this worker's.

| Name | Value | Where it lives |
| --- | --- | --- |
| `APP_BIN`, `WIN_EXE`, `WIN_DLL` | `opencode-desktop`, `opencode-desktop.exe`, `opencode-desktop.dll` — **unchanged** | `apps/desktop/Cargo.toml`'s bin, `apps/desktop-thin`, `apps/desktop-library`, `crates/win-install::EXE` |
| `BIN_NAME` (Linux install) | `larry-learn` → `/usr/bin/larry-learn` | `apps/desktop/scripts/package-linux.sh` |
| `APP_NAME` | `Larry Learn` → `Larry Learn.app` | `build-app.sh` default, `package-linux.sh` desktop entry, `package.ps1` |
| `BUNDLE_ID`, `DESKTOP_ID` | `dev.larrylearn.app` (dev bundle `dev.larrylearn.app.dev`) | `build-app.sh`, `bundle.sh`, `validate-app.sh`, the `.desktop` file name and its `Icon`/`StartupWMClass` |
| `OPENCODE_RUNE_URL_SCHEME`, `URL_SCHEME` | set by the workflow (`larry-learn`); the scripts' fallback stays `opencode-rune*` | the env var reaches all three platforms: `win_install::Product::from_build` (Windows registration and toasts), `CFBundleURLSchemes`, and the `.desktop`'s `MimeType=x-scheme-handler/…` |
| `--version` | `larry-learn <version> (<channel>)` | `boot.rs`; asserted by `build-app.sh`, `validate-app.sh`, `package.ps1`, and matched by `scripts/release/package-linux-tarball.sh`'s `*" $version ($channel)"` |

Renaming the binaries later means changing `[[bin]]` in `apps/desktop/Cargo.toml`, `apps/desktop-thin`,
`apps/desktop-library` and `crates/win-install::EXE` together, then the workflow's three names.

