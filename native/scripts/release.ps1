# Publish this version of the native app as a GitHub release, which is where installed copies look for updates.
#   $env:MOSHPIT_UPDATE_REPO = 'owner/name'            (a public repository: the app reads it without signing in;
#                                                       ov3rdriver-rgb/native-app-releases when not set)
#   $env:MOSHPIT_UPDATE_PUBKEY = '<the public key>'    (cargo packager signer generate --path <file>, once)
#   $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY = '<the private key file>'
#   powershell -File native/scripts/release.ps1 [-Notes <file>] [-Draft]
# It packages (package.ps1), then makes the release native-v<version> with the installer, the portable zip and
# latest-windows-x86_64.json. Installed copies of older versions offer it from then on (-Draft: not until the
# draft is published on GitHub). Raise the version in native/Cargo.toml first: a version that has a release is
# refused. Needs the GitHub CLI signed in (gh auth status). macOS and Linux packages come from the `native`
# workflow, which publishes the same way when the code is on GitHub.
param([string]$Notes, [switch]$Draft)
$ErrorActionPreference = 'Stop'
if (-not $env:MOSHPIT_UPDATE_REPO) { $env:MOSHPIT_UPDATE_REPO = 'ov3rdriver-rgb/native-app-releases' }
if (-not $env:MOSHPIT_UPDATE_PUBKEY) { throw 'Set MOSHPIT_UPDATE_PUBKEY to the public key.' }
if (-not $env:CARGO_PACKAGER_SIGN_PRIVATE_KEY) { throw 'Set CARGO_PACKAGER_SIGN_PRIVATE_KEY to the private key (a file or its text).' }
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw 'The GitHub CLI (gh) is not installed.' }
if (-not (Get-Command cargo-packager -ErrorAction SilentlyContinue) -and -not (Test-Path "$env:USERPROFILE\.cargo\bin\cargo-packager.exe")) { throw 'cargo-packager is not installed (cargo install cargo-packager --locked): the update is the installer.' }
$native = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
Push-Location $native
try {
    $version = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'app' } | Select-Object -ExpandProperty version
} finally {
    Pop-Location
}
$tag = "native-v$version"
gh release view $tag --repo $env:MOSHPIT_UPDATE_REPO *> $null
if ($LASTEXITCODE -eq 0) { throw "$tag is already released in $($env:MOSHPIT_UPDATE_REPO): raise the version in native/Cargo.toml." }
if ($Notes) { $env:MOSHPIT_UPDATE_NOTES = (Resolve-Path $Notes).Path }
& (Join-Path $PSScriptRoot 'package.ps1')
$out = Join-Path $native 'target\package'
$files = @((Join-Path $out "app_${version}_x64-setup.exe"), (Join-Path $out "app-$version-windows-x64.zip"), (Join-Path $out 'latest-windows-x86_64.json'))
foreach ($f in $files) { if (-not (Test-Path $f)) { throw "$f is missing." } }
# The feed must be this version's (an older one left in the folder would send installed copies nowhere).
if ((Get-Content $files[2] -Raw | ConvertFrom-Json).version -ne $version) { throw 'latest-windows-x86_64.json is not for this version.' }
$more = @('--repo', $env:MOSHPIT_UPDATE_REPO, '--title', "app $version")
if ($Notes) { $more += @('--notes-file', $env:MOSHPIT_UPDATE_NOTES) } else { $more += @('--notes', "app $version") }
if ($Draft) { $more += '--draft' }
gh release create $tag @files @more
if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }
Write-Host "released $tag in $($env:MOSHPIT_UPDATE_REPO)"
