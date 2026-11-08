# Package the native app for Windows (NATIVE-PLAN N4): a portable zip (app.exe, cli.exe, a readme and the
# third-party licences, listed from cargo metadata) and, when cargo-packager is installed, an NSIS installer.
#   powershell -File native/scripts/package.ps1
# Output: native/target/package/. Working names only: there is no product name yet.
$ErrorActionPreference = 'Stop'
$native = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
Push-Location $native
try {
    cargo build --release -p app -p cli
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $version = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'app' } | Select-Object -ExpandProperty version
    $out = Join-Path $native 'target\package'
    $stage = Join-Path $out "app-$version-windows-x64"
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item target\release\app.exe, target\release\cli.exe $stage

    # Every crate in the build and its licence.
    $meta = cargo metadata --format-version 1 | ConvertFrom-Json
    $lines = $meta.packages | Where-Object { $_.source } | Sort-Object name, version | ForEach-Object { "{0} {1}: {2}" -f $_.name, $_.version, ($(if ($_.license) { $_.license } else { 'see its repository' })) }
    $notice = @"
Third-party software in this build (Rust crates, with their licences as they declare them).
FilmCraft (github.com/storytold/filmcraft) supplies the codecs; its crates are MIT OR Apache-2.0.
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
    } else {
        Write-Host 'cargo-packager is not installed (cargo install cargo-packager --locked): no installer this time.'
    }
} finally {
    Pop-Location
}
