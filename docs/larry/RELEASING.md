# Releasing Larry Learn

Everything here runs on GitHub-hosted runners. There is no Blacksmith runner, no Azure Artifact
Signing, no Apple Developer account wired up, and no OpenCode infrastructure: the upstream workflows
those needed are gone.

Two workflows:

| File | Runs when | Does |
| --- | --- | --- |
| [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) | a push to `main`, a pull request, manually | `scripts/guardrails.sh`, then `cargo check --workspace --locked` |
| [`.github/workflows/release.yml`](../../.github/workflows/release.yml) | a `v*` tag push, `workflow_dispatch` | builds Linux, macOS and Windows artifacts, then publishes them as a GitHub Release |

## Cutting a release

```sh
git tag v0.1.0
git push origin v0.1.0
```

That is the whole procedure. The tag's name is the version (`v0.1.0` → `0.1.0`, the `stable`
channel); `Cargo.toml` is never edited, because the version and channel are compiled in from
`OPENCODE_RUNE_VERSION` / `OPENCODE_RUNE_BUILD_CHANNEL` (see `apps/desktop/build.rs`).

The run builds every platform, then the `publish` job creates the release `v0.1.0` with all the
artifacts and a single `SHA256SUMS`. A release is only ever *published* complete: if a required
platform is missing, the release stays a draft, the artifacts that exist are attached, and the run
fails so the missing leg gets looked at. Re-running the workflow (or the failed job) publishes it.

## Testing the pipeline before you tag

```
gh workflow run release.yml --ref <branch> -f prerelease=true
```

That builds the same artifacts as `0.0.0-dev-<run number>` on the `dev` channel, and parks them in a
**draft** release named `dev-<short sha>` (marked prerelease unless you pass `-f prerelease=false`).
Nothing is published and no tag is created. Delete the draft when you are done.

The draft is the place to check: the platform runs green, the artifacts install, the release body
reads correctly. A draft that is missing an optional platform only warns.

## What each release contains

| Platform | Artifacts | What it is |
| --- | --- | --- |
| linux x64 | `Larry-Learn-<version>-linux-x64.AppImage` | one file, `chmod +x` and run; carries the menu entry, icons and the bundled OpenCode CLI |
| | `Larry-Learn-<version>-linux-x64.deb` | Debian/Ubuntu package, `apt install ./…deb`; installs `/usr/bin/larry-learn`, the desktop entry, hicolor icons and an AppArmor profile for the browser sandbox |
| | `Larry-Learn-<version>-linux-x64.rpm` | the same install as the `.deb` |
| | `Larry-Learn-<version>-linux-x64.tar.gz` | portable: the binary, `icons/`, the `.desktop` file and the licences, unpacked anywhere; no menu entry and no bundled CLI |
| macos arm64 | `Larry-Learn-<version>-macos-arm64.dmg` | the `.app` beside a link to `/Applications` |
| | `Larry-Learn-<version>-macos-arm64.zip` | the same `.app`, for a scripted install |
| macos x64 | `…-macos-x64.dmg`, `…-macos-x64.zip` | the same, Intel; best effort (the leg may be skipped by GitHub) |
| windows x64 | `Larry-Learn-<version>-windows-x64-setup.exe` | per-user install, no administrator: the app, the Start menu and Apps & features entries, the toast identity, the URL scheme |
| | `Larry-Learn-<version>-windows-x64.zip` | the install folder: `opencode-desktop.exe` + `opencode-desktop.dll`, the toasts' icon, the licences |
| | `Larry-Learn-<version>-windows-x64.tar.zst` | the same folder in the updater's format |
| all | `SHA256SUMS` | one manifest over every file above |

The Linux packaging is `apps/desktop/scripts/package-linux.sh` (AppImage, `.deb`, `.rpm`) plus
`scripts/release/package-linux-tarball.sh` (the tarball); macOS is
`apps/desktop/scripts/build-app.sh` plus `scripts/release/package-macos.sh`; Windows is
`scripts/release/package-windows.ps1`.

### What is deliberately not built

- **The CEF browser engine and the BetterOffice sidecars** (`apps/browser-engine`,
  `apps/office-engine`, both excluded from the Cargo workspace). The app downloads the engine it
  needs at runtime, when someone first opens a browser pane or an Office file. Building them here
  would double the run for no gain in *starting* the app.
- **`apps/web`** (the `wasm32` browser build). It is not part of the desktop app.
- **Updater deltas.** The app computes those itself from the archives.

## Unsigned builds, and how to open them

Nothing is signed or notarised unless the repository has signing secrets (below). A user who
downloads an unsigned build meets their OS's gatekeeper, once per build:

- **macOS**: the app is ad-hoc signed only, so Gatekeeper refuses the first launch. Right-click the
  app → Open, or clear the quarantine flag:
  `xattr -dr com.apple.quarantine "/Applications/Larry Learn.app"`.
- **Windows**: SmartScreen says "Windows protected your PC" → *More info* → *Run anyway*.
- **Linux**: the AppImage needs `chmod +x`; the `.deb`/`.rpm` may need `--allow-untrusted` or an
  `apt install ./file.deb`, which does not sign-check either.

## Adding signing later

The workflow already looks for these; add them as repository secrets and the signing steps turn
themselves on (the `plan` job reports which of them it found, in the run summary). Nothing else
changes.

| Secret | Used for |
| --- | --- |
| `APPLE_DEVELOPER_ID_P12` | base64 of the Developer ID Application certificate (`.p12`) |
| `APPLE_DEVELOPER_ID_PASSWORD` | that `.p12`'s password |
| `APPLE_DEVELOPER_ID_IDENTITY` | optional; the identity string, when the keychain holds more than one |
| `APPLE_ID` | the Apple ID that notarises |
| `APPLE_TEAM_ID` | its team id |
| `APPLE_APP_PASSWORD` | an app-specific password for that Apple ID |
| `WINDOWS_CERTIFICATE_PFX` | base64 of the Authenticode certificate (`.pfx`) |
| `WINDOWS_CERTIFICATE_PASSWORD` | that `.pfx`'s password |

How it fits: `scripts/release/sign-macos.sh sign` runs *before* packaging (the dmg must carry the
signed bundle) with `.github/release/larry-learn.entitlements` and the hardened runtime, and signs
the bundled `opencode-cli` with `.github/release/larry-learn-cli.entitlements` first;
`sign-macos.sh notarize` submits and staples each dmg afterwards. On Windows,
`scripts/release/sign-windows.ps1` signs the staged exe and library *before* they are archived, and
the setup exe after it is built, so the archives carry signed binaries.

## Expected build times

A cold run on a 4-core GitHub runner, with the caches cold:

| Job | Cold | Warm (`~/.cargo` restored) |
| --- | --- | --- |
| Linux x64 (`release-quick`) | 45-70 min | 30-45 min |
| macOS arm64 (`release`, fat LTO + PGO) | 60-100 min | 40-70 min |
| macOS x64 (`release`, fat LTO) | 60-100 min | 40-70 min |
| Windows x64 (`release`, fat LTO + PGO) | 60-100 min | 40-70 min |
| publish | under 2 min | under 2 min |

Job timeouts are 180 minutes (Linux, Windows), 240 (macOS) and 20 (publish). Only the cargo
registry and git checkouts are cached, not `target/`: the compiled artifacts of this workspace do
not fit on a 14 GB runner beside its image, and a restored target directory is how those runs run
out of disk. `scripts/release/free-disk.sh` reclaims what the image preinstalls before each build.

## Pieces

| File | Purpose |
| --- | --- |
| `.github/workflows/ci.yml` | guardrails + workspace check on every push and PR |
| `.github/workflows/release.yml` | the release pipeline; the `env:` block at its top is the single place the binary names, app name, bundle id and URL scheme are spelled out |
| `.github/release/upload/action.yml` | uploads a job's artifact directory with a `SHA256SUMS` beside it |
| `.github/release/write-checksums.sh`, `lib.sh` | the manifest writer and its helpers |
| `.github/release/larry-learn*.entitlements` | the Developer ID signature's entitlements |
| `scripts/release/plan.sh` | tag or dispatch → version, channel, tag, release name, draft/prerelease |
| `scripts/release/preflight.sh` | checks the files each platform's packaging reads, and writes the run's plan to the summary |
| `scripts/release/free-disk.sh` | reclaims runner disk before a build |
| `scripts/release/package-linux-tarball.sh` | the portable Linux tarball |
| `scripts/release/package-macos.sh` | `.zip` + `.dmg` from a built `.app`, and verifies the dmg mounts |
| `scripts/release/package-windows.ps1` | the Windows install folder, `.zip`, `.tar.zst` and setup |
| `scripts/release/sign-macos.sh` | Developer ID signing (`sign`) and notarisation (`notarize`) |
| `scripts/release/sign-windows.ps1` | Authenticode signing |
| `scripts/release/publish.sh` | gathers the artifacts, writes `SHA256SUMS` and the release body, creates/updates the release, uploads |

## Things that will need changing when `apps/**` finishes its rebrand

These live in `apps/**` (not here) and the pipeline reads them; the ones marked *blocking* stop a
platform from building, and the workflow's `env:` block is where the renames land on this side:

- **Blocking macOS**: `apps/desktop/scripts/build-app.sh` compares the built binary's `--version`
  against `opencode-rune <version> (<channel>)`, but the binary now reports `larry-learn …`
  (`apps/desktop/src/workspace/lifecycle/launch/boot.rs`). It also still names the bundle
  `OpenCode (Rune)` by default, which the workflow overrides with `OPENCODE_RUNE_APP_NAME`.
- **Blocking Windows** (only if you use it instead of `scripts/release/package-windows.ps1`):
  `apps/installer/scripts/package.ps1` expects the same `opencode-rune` version string, and names
  its files `OpenCode-Rune-*`.
- The Windows install folder must keep `opencode-desktop.exe` + `opencode-desktop.dll` until
  `crates/win-install`'s `EXE` and `apps/desktop-thin`'s library name change together; the workflow
  passes those two names from its `env:` block.
