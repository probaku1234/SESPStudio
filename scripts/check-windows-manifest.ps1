param([string]$Executable = "target/debug/sesp-desktop.exe")

$ErrorActionPreference = 'Stop'
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
$tool = Get-ChildItem -Path $kits -Filter mt.exe -Recurse -File |
    Where-Object { $_.DirectoryName -match '[\\/]x64$' } |
    Sort-Object FullName -Descending | Select-Object -First 1
if (-not $tool) { throw 'Windows SDK manifest tool (mt.exe) not found.' }
$output = Join-Path ([System.IO.Path]::GetTempPath()) ("sesp-manifest-{0}.xml" -f [guid]::NewGuid())
try {
    & $tool.FullName "-inputresource:${Executable};#1" "-out:$output"
    if ($LASTEXITCODE -ne 0) { throw 'Executable does not contain a readable manifest.' }
    [xml]$manifest = Get-Content -LiteralPath $output -Raw
    $identity = $manifest.SelectSingleNode("//*[local-name()='assemblyIdentity' and @name='Microsoft.Windows.Common-Controls' and @version='6.0.0.0']")
    if (-not $identity) { throw 'The manifest does not activate Common Controls version 6.' }
    Write-Host 'Common Controls version 6 manifest is present.'
} finally {
    Remove-Item -LiteralPath $output -ErrorAction SilentlyContinue
}
