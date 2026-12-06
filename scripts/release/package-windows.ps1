# Builds Larry Learn's Windows release artifacts into -Out.
#
#   Larry-Learn-<version>-windows-<arch>.zip          the install folder: the thin exe, the app
#                                                    library beside it, the toasts' icon, the
#                                                    licences (DEFLATE; what a manual download is)
#   Larry-Learn-<version>-windows-<arch>.tar.zst      the same folder, what the updater downloads
#   Larry-Learn-<version>-windows-<arch>-setup.exe    the setup, with the .tar.zst embedded
#
# This is the release pipeline's own packaging (scripts/release/); apps/installer/scripts/
# package.ps1 remains the richer path (its -Payload mode builds the setup from an archive built
# before, and it applies the profile-guided optimisation profile through release.ps1). Both stage
# the same install folder: apps/desktop-thin's loader finds the app library by the exe's own name,
# and win_install::EXE names the file the updater replaces, so -ExeName and -DllName must stay the
# names those two read.
#
#   pwsh scripts/release/package-windows.ps1 -Out <folder> [-Sign] [-NoSetup]
#   pwsh scripts/release/package-windows.ps1 -Out <folder> -SetupOnly -Payload <archive.tar.zst>
#
# Environment, as the macOS and Linux builds read it:
#   OPENCODE_RUNE_VERSION, OPENCODE_RUNE_BUILD_CHANNEL   required; the exe must report them
#   OPENCODE_RUNE_BUNDLE_CLI                            1 bundles opencode-cli from npm; default 0,
#                                                       because a Larry Learn build runs its tutor
#                                                       as an ACP agent and does not ship that CLI
#   WINDOWS_CERTIFICATE_PFX, WINDOWS_CERTIFICATE_PASSWORD   with -Sign (scripts/release/sign-windows.ps1)
param(
    [Parameter(Mandatory)] [string] $Out,
    [ValidateSet('', 'x64', 'arm64')] [string] $Arch = '',
    [string] $Cargo = 'cargo',
    [string] $ExeStem = 'opencode-desktop-thin',
    [string] $ExeName = 'opencode-desktop',
    [string] $DllStem = 'opencode_desktop_app',
    [string] $DllName = 'opencode-desktop.dll',
    [string] $SetupBin = 'opencode-rune-setup',
    [string] $Payload = '',
    [switch] $SetupOnly,
    [switch] $SkipBuild,
    [switch] $NoSetup,
    [switch] $Sign
)
$ErrorActionPreference = 'Stop'

$version = $env:OPENCODE_RUNE_VERSION
$channel = $env:OPENCODE_RUNE_BUILD_CHANNEL
if (-not $version -or -not $channel) { throw 'Set OPENCODE_RUNE_VERSION and OPENCODE_RUNE_BUILD_CHANNEL.' }
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$hostArch = if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'arm64' } else { 'x64' }
if (-not $Arch) { $Arch = $hostArch }
$triple = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Arch]
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$binDir = Join-Path $target "$triple/release"
$stem = "Larry-Learn-$version-windows-$Arch"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$artifacts = @()

function Invoke-Cargo([string[]] $Arguments) {
    $parts = $Cargo -split ' '
    & $parts[0] @($parts | Select-Object -Skip 1) @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed" }
}

$embed = ''
if (-not $SetupOnly) {
    if (-not $SkipBuild) {
        # The shipped build: fat LTO and the profile-guided optimisation profile of the target
        # (apps/desktop/scripts/release.ps1). The app is the library; the thin exe loads it.
        & (Join-Path $root 'apps/desktop/scripts/release.ps1') -Cargo $Cargo -Target $triple -Package 'opencode-desktop-library'
        if ($LASTEXITCODE -ne 0) { throw 'the release build of the app library failed' }
        Invoke-Cargo @('build', '--release', '--locked', '-p', $ExeStem, '--target', $triple)
    }

    $stage = Join-Path $Out 'stage'
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    New-Item -ItemType Directory $stage | Out-Null
    Copy-Item (Join-Path $binDir "$ExeStem.exe") (Join-Path $stage "$ExeName.exe")
    Copy-Item (Join-Path $binDir "$DllStem.dll") (Join-Path $stage $DllName)
    $exe = Join-Path $stage "$ExeName.exe"
    $reported = (& $exe --version | Out-String).Trim()
    if (-not $reported.Contains("$version ($channel)")) {
        throw "$ExeName.exe reported '$reported', expected version '$version' on channel '$channel'"
    }
    if ($env:OPENCODE_RUNE_BUNDLE_CLI -eq '1') {
        $js = if (Get-Command bun -ErrorAction SilentlyContinue) { 'bun' } elseif (Get-Command node -ErrorAction SilentlyContinue) { 'node' } else { throw 'Need bun or node on PATH to fetch the bundled opencode-cli.' }
        & $js (Join-Path $root 'scripts/fetch-cli.mjs') --target "windows-$Arch" --dest $stage --channel $channel
        if ($LASTEXITCODE -ne 0) { throw 'fetching the bundled opencode-cli failed' }
    }
    Copy-Item (Join-Path $root 'apps/desktop/assets/icon/art-512.png') (Join-Path $stage 'notification-icon.png')
    Copy-Item (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE')
    Copy-Item (Join-Path $root 'LICENSE-AGPL') (Join-Path $stage 'LICENSE-AGPL')
    Copy-Item (Join-Path $root 'NOTICE') (Join-Path $stage 'NOTICE')
    Copy-Item (Join-Path $root 'THIRD_PARTY_NOTICES.md') (Join-Path $stage 'THIRD_PARTY_NOTICES.md')
    # Signed before they are archived: a signature does not survive inside a zip, and the files
    # the setup installs are the ones in the archive.
    if ($Sign) {
        & (Join-Path $PSScriptRoot 'sign-windows.ps1') -Files @((Join-Path $stage "$ExeName.exe"), (Join-Path $stage $DllName))
    }

    $zip = Join-Path $Out "$stem.zip"
    Remove-Item -Force $zip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    $tarZst = Join-Path $Out "$stem.tar.zst"
    Remove-Item -Force $tarZst -ErrorAction SilentlyContinue
    $entries = @(Get-ChildItem -LiteralPath $stage | Sort-Object Name | ForEach-Object Name)
    & "$env:SystemRoot\System32\tar.exe" --format paxr --zstd --options 'zstd:compression-level=19,zstd:threads=0' -cf $tarZst -C $stage -- @entries
    if ($LASTEXITCODE -ne 0) { throw "creating $tarZst failed" }
    Remove-Item -Recurse -Force $stage
    $embed = $tarZst
    $artifacts += $zip, $tarZst
}

if (-not $NoSetup) {
    if ($SetupOnly) {
        if (-not $Payload) { throw 'Set -Payload to the .tar.zst the setup embeds.' }
        $embed = (Resolve-Path $Payload).Path
    }
    # The setup embeds the archive at build time (apps/installer/build.rs reads it), so the archive
    # the updater downloads and the files the setup installs are the same ones.
    $env:OPENCODE_RUNE_SETUP_PAYLOAD = $embed
    try {
        Invoke-Cargo @('build', '--release', '--locked', '-p', $SetupBin, '--target', $triple)
    } finally {
        Remove-Item Env:OPENCODE_RUNE_SETUP_PAYLOAD
    }
    $setup = Join-Path $Out "$stem-setup.exe"
    Copy-Item (Join-Path $binDir "$SetupBin.exe") $setup -Force
    if ($Sign) {
        & (Join-Path $PSScriptRoot 'sign-windows.ps1') -Files @($setup)
    }
    $artifacts += $setup
}

foreach ($file in $artifacts) {
    $hash = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLowerInvariant()
    '{0}  {1}  {2:N0} bytes' -f $hash, (Split-Path -Leaf $file), (Get-Item $file).Length
}
if ($env:GITHUB_STEP_SUMMARY) {
    $rows = foreach ($file in $artifacts) {
        '| `{0}` | {1} MiB |' -f (Split-Path -Leaf $file), [math]::Round((Get-Item $file).Length / 1MB)
    }
    @('', '| file | size |', '| --- | --- |') + $rows | Add-Content $env:GITHUB_STEP_SUMMARY
}
