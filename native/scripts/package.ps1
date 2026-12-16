# Package the native app for Windows (NATIVE-PLAN N4): a portable zip (app.exe, cli.exe, a readme and the
# third-party licences, listed from cargo metadata) and, when cargo-packager is installed, an NSIS installer.
#   powershell -File native/scripts/package.ps1
# Output: native/target/package/. Working names only: there is no product name yet.
# Updates come from GitHub Releases: with MOSHPIT_UPDATE_REPO (owner/name of a public repository; its releases
# are tagged native-v<version>), MOSHPIT_UPDATE_PUBKEY (the public key, built into the app) and
# CARGO_PACKAGER_SIGN_PRIVATE_KEY (the private key, a file or its text; its password in
# CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD) set, the installer is signed and latest-windows-x86_64.json is
# written beside it; native/scripts/release.ps1 publishes both. `cargo packager signer generate --path <file>`
# makes the keys, once; keep the private one out of the repository. (MOSHPIT_UPDATE_BASE and MOSHPIT_UPDATE_URL
# name another host instead.)
$ErrorActionPreference = 'Stop'
$native = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
Push-Location $native
try {
    $version = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'app' } | Select-Object -ExpandProperty version
    # GitHub Releases: the app asks the newest release for its feed; the feed points into this version's release.
    if ($env:MOSHPIT_UPDATE_REPO) {
        if (-not $env:MOSHPIT_UPDATE_URL) { $env:MOSHPIT_UPDATE_URL = "https://github.com/$($env:MOSHPIT_UPDATE_REPO)/releases/latest/download/latest-{{target}}-{{arch}}.json" }
        if (-not $env:MOSHPIT_UPDATE_BASE) { $env:MOSHPIT_UPDATE_BASE = "https://github.com/$($env:MOSHPIT_UPDATE_REPO)/releases/download/native-v$version" }
    }
    # The app asks <base>/latest-<system>-<processor>.json (built in; a build without it has no updates).
    if ($env:MOSHPIT_UPDATE_BASE -and -not $env:MOSHPIT_UPDATE_URL) { $env:MOSHPIT_UPDATE_URL = $env:MOSHPIT_UPDATE_BASE.TrimEnd('/') + '/latest-{{target}}-{{arch}}.json' }
    if ($env:MOSHPIT_UPDATE_URL -and -not $env:MOSHPIT_UPDATE_PUBKEY) { throw 'MOSHPIT_UPDATE_URL is set without MOSHPIT_UPDATE_PUBKEY: the app would refuse every update.' }
    if (-not $env:MOSHPIT_UPDATE_URL) { Write-Host 'No MOSHPIT_UPDATE_REPO: this build will not look for updates.' }
    cargo build --release -p app -p cli
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $out = Join-Path $native 'target\package'
    $stage = Join-Path $out "app-$version-windows-x64"
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item target\release\app.exe, target\release\cli.exe $stage
    # The vision models (MediaPipe, Apache-2.0; pnpm models fetches them, checksum-pinned), next to the executables.
    $models = Join-Path (Split-Path -Parent $native) 'apps\desktop\resources\models'
    if (Test-Path (Join-Path $models 'face_landmarker.task')) {
        New-Item -ItemType Directory -Force (Join-Path $stage 'models') | Out-Null
        'face_landmarker.task', 'selfie_multiclass_256x256.tflite', 'efficientdet_lite0.tflite', 'pose_landmarker_lite.task' | ForEach-Object { Copy-Item (Join-Path $models $_) (Join-Path $stage 'models') }
    } else {
        Write-Host 'No vision models (run pnpm models): face mesh and the AI cut-out will be off in this package.'
    }

    # Every crate in the build and its licence.
    $meta = cargo metadata --format-version 1 | ConvertFrom-Json
    $lines = $meta.packages | Where-Object { $_.source } | Sort-Object name, version | ForEach-Object { "{0} {1}: {2}" -f $_.name, $_.version, ($(if ($_.license) { $_.license } else { 'see its repository' })) }
    $notice = @"
Third-party software in this build (Rust crates, with their licences as they declare them).
FilmCraft (github.com/storytold/filmcraft) supplies the codecs; its crates are MIT OR Apache-2.0.
EffectCraft (github.com/storytold/effectcraft) supplies the face landmarker and the TensorFlow Lite interpreter
(crates/vision vendors its interpreter); MIT OR Apache-2.0.
The models in models/ are Google's MediaPipe Face Landmarker, multiclass selfie segmenter, EfficientDet-Lite0
object detector and Pose Landmarker, Apache-2.0
(https://developers.google.com/mediapipe).
Full licence texts are in each crate's repository.

$($lines -join "`r`n")
"@
    [IO.File]::WriteAllText((Join-Path $stage 'THIRD-PARTY.txt'), $notice, (New-Object Text.UTF8Encoding($false)))
    $readme = @"
app $version (working name), a preview of the native Moshpit rebuild.

app.exe   the desktop app. Open a .mosh project (File > Open, or pass it on the command line), drop images,
          videos and songs on the window, edit on the timeline and in the rack, export from File > Export.
cli.exe   the command line: cli render | play | analyze | serve | bench | effects (run it for the usage).

The app runs the control API (WebSocket JSON-RPC, ~/.moshpit/control.json) that the Moshpit MCP server drives.
"@
    [IO.File]::WriteAllText((Join-Path $stage 'README.txt'), $readme, (New-Object Text.UTF8Encoding($false)))
    $zip = "$stage.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Compress-Archive -Path "$stage\*" -DestinationPath $zip
    Write-Host "portable: $zip"

    if (Get-Command cargo-packager -ErrorAction SilentlyContinue) {
        cargo packager --release -p app --formats nsis --out-dir $out
        if ($LASTEXITCODE -ne 0) { throw 'cargo packager failed' }
        if ($env:CARGO_PACKAGER_SIGN_PRIVATE_KEY -and $env:MOSHPIT_UPDATE_BASE) {
            if ($env:MOSHPIT_UPDATE_NOTES) { node (Join-Path $PSScriptRoot 'feed.mjs') $out $version $env:MOSHPIT_UPDATE_BASE $env:MOSHPIT_UPDATE_NOTES } else { node (Join-Path $PSScriptRoot 'feed.mjs') $out $version $env:MOSHPIT_UPDATE_BASE }
            if ($LASTEXITCODE -ne 0) { throw 'writing the update feed failed' }
        } else {
            Write-Host 'No CARGO_PACKAGER_SIGN_PRIVATE_KEY or MOSHPIT_UPDATE_BASE: no update feed this time.'
        }
    } else {
        Write-Host 'cargo-packager is not installed (cargo install cargo-packager --locked): no installer this time.'
    }
} finally {
    Pop-Location
}
