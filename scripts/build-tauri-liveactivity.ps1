[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
. (Join-Path $PSScriptRoot 'module-sources.ps1')
$moduleRoot = Resolve-QingModuleSource 'liveactivity'
$uiRoot = Join-Path $moduleRoot 'ui-src'
$appRoot = Join-Path $repoRoot 'QingToolbox.Tauri'
$resourceRoot = Join-Path $appRoot 'src-tauri/resources/modules/qing.liveactivity'
$installedBinary = [IO.Path]::GetFullPath((Join-Path $resourceRoot 'bin/qing-liveactivity-module.exe'))
$running = @(Get-CimInstance Win32_Process -Filter "Name='qing-liveactivity-module.exe'" | Where-Object {
    $_.ExecutablePath -and [IO.Path]::GetFullPath($_.ExecutablePath) -eq $installedBinary
})
if ($running.Count -gt 0) {
    throw "Unload Qing Island in the development toolbox before replacing its resources (PID $($running.ProcessId -join ', ')). Settings will be preserved."
}
$cargoBin = Join-Path $HOME '.cargo\bin'
if (Test-Path -LiteralPath $cargoBin) { $env:Path = "$cargoBin;$env:Path" }

$cargoCommand = Get-Command cargo.exe -ErrorAction SilentlyContinue
$cargoPath = if ($cargoCommand) { $cargoCommand.Source } else { Join-Path $cargoBin 'cargo.exe' }
if (-not (Test-Path -LiteralPath $cargoPath -PathType Leaf)) { throw 'cargo was not found. Install Rust stable before building Live Activity.' }
if (-not (Get-Command npm -ErrorAction SilentlyContinue)) { throw 'npm was not found. Install Node.js before building Live Activity.' }

Push-Location $uiRoot
try {
    Restore-QingModuleUiDependencies -UiRoot $uiRoot
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "Live Activity UI build failed with exit code $LASTEXITCODE" }
} finally { Pop-Location }

& $cargoPath build --manifest-path (Join-Path $moduleRoot 'Cargo.toml') --release --locked
if ($LASTEXITCODE -ne 0) { throw "Live Activity Rust module build failed with exit code $LASTEXITCODE" }

$binary = Join-Path $moduleRoot 'target/release/qing-liveactivity-module.exe'
$uiDist = Join-Path $uiRoot 'dist'
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) { throw "Live Activity binary was not produced: $binary" }
if (-not (Test-Path -LiteralPath (Join-Path $uiDist 'index.html') -PathType Leaf)) { throw "Live Activity UI was not produced: $uiDist" }

$resolvedResource = [IO.Path]::GetFullPath($resourceRoot)
$expectedSuffix = [IO.Path]::GetFullPath((Join-Path $appRoot 'src-tauri/resources/modules/qing.liveactivity'))
if ($resolvedResource -ne $expectedSuffix) { throw "Refusing to write outside the Live Activity resource root: $resolvedResource" }
if (Test-Path -LiteralPath $resolvedResource) {
    $reparse = @(Get-Item -LiteralPath $resolvedResource -Force; Get-ChildItem -LiteralPath $resolvedResource -Force -Recurse) |
        Where-Object { ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 }
    if ($reparse) { throw 'Refusing to replace reparse-point Live Activity resources.' }
}
if (Test-Path -LiteralPath $resolvedResource) { Get-ChildItem -LiteralPath $resolvedResource -Force | Remove-Item -Recurse -Force }
else { New-Item -ItemType Directory -Force -Path $resolvedResource | Out-Null }
New-Item -ItemType Directory -Force -Path (Join-Path $resolvedResource 'bin'), (Join-Path $resolvedResource 'ui'), (Join-Path $resolvedResource 'i18n') | Out-Null
Copy-Item -LiteralPath (Join-Path $moduleRoot 'module.json') -Destination $resolvedResource -Force
Copy-Item -LiteralPath (Join-Path $moduleRoot 'icon.svg') -Destination $resolvedResource -Force
Copy-Item -LiteralPath $binary -Destination (Join-Path $resolvedResource 'bin/qing-liveactivity-module.exe') -Force
Copy-Item -Path (Join-Path $uiDist '*') -Destination (Join-Path $resolvedResource 'ui') -Recurse -Force
Copy-Item -Path (Join-Path $moduleRoot 'i18n/*') -Destination (Join-Path $resolvedResource 'i18n') -Force
Copy-Item -LiteralPath (Join-Path $moduleRoot '../../LICENSE') -Destination $resolvedResource -Force
Copy-Item -LiteralPath (Join-Path $moduleRoot 'README.md') -Destination $resolvedResource -Force
& node (Join-Path $moduleRoot '../../scripts/module-licenses.mjs') $moduleRoot (Join-Path $resolvedResource 'LICENSES.txt')
if ($LASTEXITCODE -ne 0) { throw 'Cannot collect Live Activity dependency license texts.' }
Write-Host "Live Activity module installed at $resolvedResource"
