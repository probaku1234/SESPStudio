# Builds the release programs and puts them with their licenses in target/release-package.
# Needs the list of library licenses first:
#   cargo about generate --workspace --locked --fail about.hbs -o target/THIRD-PARTY-LICENSES.html
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)

# GPUI finds the shader compiler by itself only for one version of the Windows SDK.
if (-not $env:GPUI_FXC_PATH) {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $fxc = Get-ChildItem -Path "$kits/*/x64/fxc.exe" | Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $fxc) { throw 'Windows SDK shader compiler (fxc.exe) not found.' }
    $env:GPUI_FXC_PATH = $fxc.FullName
}

cargo build --release --locked -p sesp-desktop -p sesp-mcp
if ($LASTEXITCODE -ne 0) { throw 'The release build failed.' }
& "$PSScriptRoot/check-windows-manifest.ps1" target/release/sesp-desktop.exe

$metadata = cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'sesp-desktop').version
$commit = git rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or -not $version) { throw 'The version or commit could not be read.' }

$package = 'target/release-package'
if (Test-Path $package) { Remove-Item $package -Recurse }
$folder = New-Item -ItemType Directory "$package/SESPstudio"
Copy-Item target/release/sesp-desktop.exe, target/release/sespstudio-mcp.exe, target/THIRD-PARTY-LICENSES.html $folder
Copy-Item LICENSE "$folder/LICENSE.txt"
Copy-Item crates/sesp-definitions/LICENSE "$folder/LICENSE-sesp-definitions.txt"
# The release workflow refuses to start without the guide.
Copy-Item docs/USER_GUIDE*.md $folder
Set-Content "$folder/SOURCE.txt" @"
SESPstudio $version is under the MIT License (LICENSE.txt).

Its record definitions (sesp-definitions) are under the Mozilla Public License 2.0
(LICENSE-sesp-definitions.txt). Their source is at
https://github.com/probaku1234/SESPStudio/tree/$commit/crates/sesp-definitions
"@
Compress-Archive $folder "$package/SESPstudio-$version.zip"
Get-ChildItem $folder | Format-Table Name, Length
