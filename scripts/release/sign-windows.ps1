# Signs Windows release artifacts with an Authenticode certificate. The release workflow runs this
# only when the WINDOWS_* secrets exist (docs/larry/RELEASING.md); unsigned builds are the default.
#
#   pwsh scripts/release/sign-windows.ps1 -Files dist/Larry-Learn-0.1.0-windows-x64.zip,
#     dist/Larry-Learn-0.1.0-windows-x64-setup.exe
#
# Environment:
#   WINDOWS_CERTIFICATE_PFX       base64 of the Authenticode certificate's .pfx
#   WINDOWS_CERTIFICATE_PASSWORD  that .pfx's password
param(
    [Parameter(Mandatory)] [string[]] $Files,
    [string] $TimestampUrl = 'http://timestamp.digicert.com'
)
$ErrorActionPreference = 'Stop'

$pfx = $env:WINDOWS_CERTIFICATE_PFX
$password = $env:WINDOWS_CERTIFICATE_PASSWORD
if (-not $pfx -or -not $password) { throw 'Set WINDOWS_CERTIFICATE_PFX and WINDOWS_CERTIFICATE_PASSWORD.' }

$work = Join-Path $env:RUNNER_TEMP 'windows-signing'
New-Item -ItemType Directory -Force $work | Out-Null
$certificate = Join-Path $work 'certificate.pfx'
[IO.File]::WriteAllBytes($certificate, [Convert]::FromBase64String($pfx))

try {
    $signtool = (Get-Command signtool.exe -ErrorAction SilentlyContinue).Source
    if (-not $signtool) {
        $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending
        if (-not $found) { throw 'signtool.exe is not on PATH and not in the Windows SDK.' }
        $signtool = @($found)[0].FullName
    }
    foreach ($file in $Files) {
        if (-not (Test-Path $file)) { throw "no $file to sign" }
        & $signtool sign /fd SHA256 /td SHA256 /tr $TimestampUrl /f $certificate /p $password $file
        if ($LASTEXITCODE -ne 0) { throw "signing $file failed" }
        $signature = Get-AuthenticodeSignature $file
        if ($signature.Status -ne 'Valid') { throw "$file's signature is $($signature.Status)" }
        "signed {0}: {1}" -f (Split-Path -Leaf $file), $signature.SignerCertificate.Subject
    }
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
