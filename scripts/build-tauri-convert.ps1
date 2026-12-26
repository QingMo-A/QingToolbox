[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
. (Join-Path $PSScriptRoot 'module-sources.ps1')
$moduleRoot = Resolve-QingModuleSource 'convert'
$uiRoot = Join-Path $moduleRoot 'ui-src'
$resourceRoot = [IO.Path]::GetFullPath((Join-Path $repoRoot 'QingToolbox.Tauri/src-tauri/resources/modules/qing.convert'))
$resources = [IO.Path]::GetFullPath((Join-Path $repoRoot 'QingToolbox.Tauri/src-tauri/resources/modules'))
if (-not $resourceRoot.StartsWith($resources+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)) { throw 'Unexpected converter stage path.' }
$cargoBin = Join-Path $HOME '.cargo/bin'
if (Test-Path -LiteralPath $cargoBin) { $env:Path = $cargoBin + [IO.Path]::PathSeparator + $env:Path }
Push-Location $uiRoot
try {
    Restore-QingModuleUiDependencies -UiRoot $uiRoot
    npm run build
    if ($LASTEXITCODE -ne 0) { throw 'Converter frontend build failed.' }
} finally { Pop-Location }
& cargo build --manifest-path (Join-Path $moduleRoot 'Cargo.toml') --release --locked
if ($LASTEXITCODE -ne 0) { throw 'Converter backend build failed.' }
if (Test-Path -LiteralPath $resourceRoot) {
    if (((Get-Item -LiteralPath $resourceRoot).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Refusing a reparse-point stage.' }
    $held = @(Get-CimInstance Win32_Process | Where-Object {$_.ExecutablePath -and $_.ExecutablePath.StartsWith($resourceRoot+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)})
    if ($held.Count -gt 0) { throw 'Unload the development converter module before rebuilding its stage.' }
    foreach ($child in Get-ChildItem -LiteralPath $resourceRoot -Force) {
        $resolved = [IO.Path]::GetFullPath($child.FullName)
        if (-not $resolved.StartsWith($resourceRoot+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe stage cleanup path.' }
        if (($child.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Refusing a reparse-point stage child.' }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
New-Item -ItemType Directory -Force -Path $resourceRoot,(Join-Path $resourceRoot 'bin'),(Join-Path $resourceRoot 'ui'),(Join-Path $resourceRoot 'i18n'),(Join-Path $resourceRoot 'engine') | Out-Null
foreach ($file in @('module.json','icon.svg','README.md','THIRD_PARTY_NOTICES.md')) { Copy-Item -LiteralPath (Join-Path $moduleRoot $file) -Destination $resourceRoot -Force }
Copy-Item -LiteralPath (Join-Path $moduleRoot 'target/release/qing-convert-module.exe') -Destination (Join-Path $resourceRoot 'bin/qing-convert-module.exe') -Force
Copy-Item -Path (Join-Path $uiRoot 'dist/*') -Destination (Join-Path $resourceRoot 'ui') -Recurse -Force
Copy-Item -Path (Join-Path $moduleRoot 'i18n/*') -Destination (Join-Path $resourceRoot 'i18n') -Force
Copy-Item -LiteralPath (Join-Path $moduleRoot 'engine/word-to-pdf.ps1') -Destination (Join-Path $resourceRoot 'engine') -Force
Copy-Item -LiteralPath (Join-Path $moduleRoot '../../LICENSE') -Destination $resourceRoot -Force
& node (Join-Path $moduleRoot '../../scripts/module-licenses.mjs') $moduleRoot (Join-Path $resourceRoot 'LICENSES.txt')
if ($LASTEXITCODE -ne 0) { throw 'Cannot collect converter dependency license texts.' }
Write-Host "Qing Convert installed into development resources: $resourceRoot"
