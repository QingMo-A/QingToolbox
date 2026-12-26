[CmdletBinding()]
param(
    [switch]$SkipModuleBuild,
    [switch]$Smoke,
    [switch]$Zip,
    [string]$OutputDirectory,
    [ValidateSet('portable-preview', 'production')]
    [string]$Distribution = 'portable-preview'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'tauri-packaging-path.ps1')

$repoRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$appRoot = Join-Path $repoRoot 'QingToolbox.Tauri'
$rustRoot = Join-Path $appRoot 'src-tauri'
$releaseRoot = Join-Path $rustRoot 'target\release'
$artifactsDirectory = [IO.Path]::GetFullPath((Join-Path $repoRoot 'artifacts'))
$artifactRoot = if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    Join-Path $artifactsDirectory 'tauri-portable'
} else {
    [IO.Path]::GetFullPath($OutputDirectory)
}
$stageRoot = Join-Path $artifactRoot 'QingToolbox'
$outputExe = Join-Path $stageRoot 'QingToolbox.exe'
$builtExe = Join-Path $releaseRoot 'qingtoolbox-tauri.exe'
$builtResources = Join-Path $releaseRoot 'resources'
$cacheScript = Join-Path $PSScriptRoot 'tauri-build-cache.mjs'

function Assert-ArtifactPath {
    param([Parameter(Mandatory = $true)][string]$Path)

    $root = [IO.Path]::GetFullPath($artifactRoot).TrimEnd([IO.Path]::DirectorySeparatorChar)
    $resolved = [IO.Path]::GetFullPath($Path)
    $prefix = $root + [IO.Path]::DirectorySeparatorChar
    if (-not $resolved.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) -and
        $resolved -ne $root) {
        throw "Refusing to modify a path outside the selected Tauri artifact root: $resolved"
    }
    return $resolved
}

$artifactsPrefix = $artifactsDirectory.TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
if (-not $artifactRoot.StartsWith($artifactsPrefix, [StringComparison]::OrdinalIgnoreCase) -or
    $artifactRoot -eq $artifactsDirectory) {
    throw "Refusing to write outside the repository artifacts directory: $artifactRoot"
}

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [Parameter(Mandatory = $true)][scriptblock]$Action
    )

    Write-Host "`n==> $Label"
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "$Label failed with exit code $LASTEXITCODE."
    }
}

function Stop-WorkspaceTauriHosts {
    # A running portable executable keeps its image locked on Windows. Stop
    # only hosts produced by this checkout before replacing generated stages;
    # installed/user copies are deliberately outside these exact paths.
    $candidatePaths = @(
        (Join-Path $repoRoot 'QingToolbox.Tauri\src-tauri\target\debug\qingtoolbox-tauri.exe'),
        (Join-Path $repoRoot 'QingToolbox.Tauri\src-tauri\target\release\qingtoolbox-tauri.exe'),
        (Join-Path $repoRoot 'artifacts\tauri-production\QingToolbox\QingToolbox.exe'),
        (Join-Path $repoRoot 'artifacts\tauri-portable\QingToolbox\QingToolbox.exe')
    ) | ForEach-Object { [IO.Path]::GetFullPath($_) }
    $candidateSet = @{}
    foreach ($path in $candidatePaths) { $candidateSet[$path] = $true }
    # Querying Win32_Process can block for minutes when the local WMI provider
    # is unhealthy. Get-Process exposes the executable path without depending
    # on WMI and is sufficient because the candidate set contains exact paths.
    foreach ($process in @(Get-Process | Where-Object {
        try {
            $path = $_.Path
            -not [string]::IsNullOrWhiteSpace($path) -and
                $candidateSet.ContainsKey([IO.Path]::GetFullPath($path))
        }
        catch { $false }
    })) {
        Write-Host "Stopping workspace Tauri host PID $($process.Id) before rebuilding..."
        & taskkill.exe /PID $process.Id /T /F | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Failed to stop workspace Tauri host PID $($process.Id)." }
    }
}

function Resolve-Cargo {
    $cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if ($cargo) { return $cargo.Source }
    $candidate = Join-Path $HOME '.cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
    throw 'cargo was not found. Install Rust stable before building the Tauri host.'
}

function Get-ProjectVersion {
    $cargoToml = Get-Content -LiteralPath (Join-Path $rustRoot 'Cargo.toml') -Raw
    $match = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw 'Unable to resolve the Tauri host version from Cargo.toml.' }
    return $match.Groups[1].Value
}

function Get-PortableFiles {
    param([Parameter(Mandatory = $true)][string]$Root)

    $files = @(
        Get-ChildItem -LiteralPath $Root -File -Recurse |
            Where-Object { $_.Name -notin @('portable-manifest.json') }
    )
    return @($files | ForEach-Object {
        $relative = (Get-TauriRelativePath -Root $Root -Path $_.FullName).Replace('\', '/')
        [ordered]@{
            path = $relative
            size = $_.Length
            sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    })
}

$cargoPath = Resolve-Cargo
$env:Path = "$(Split-Path -Parent $cargoPath);$env:Path"
$version = Get-ProjectVersion

if (-not (Test-Path -LiteralPath (Join-Path $appRoot 'package.json') -PathType Leaf)) {
    throw "Tauri application was not found: $appRoot"
}
if (-not (Test-Path -LiteralPath (Join-Path $rustRoot 'tauri.conf.json') -PathType Leaf)) {
    throw "Tauri configuration was not found: $rustRoot"
}

# Keep the switch for callers of the existing script, but host packaging is
# independent of module builds. Modules are built and released as .qmod files.

$buildFingerprint = & node $cacheScript fingerprint host
if ($LASTEXITCODE -ne 0) { throw 'Cannot fingerprint Tauri build inputs.' }
Push-Location $appRoot
try {
    # tauri build runs beforeBuildCommand once; that Vue build includes typecheck.
    # Clear the generated Tauri resource directory so an incremental build
    # cannot retain modules from the old bundled-module release.
    $expectedReleaseResources = [IO.Path]::GetFullPath((Join-Path $rustRoot 'target\release\resources'))
    if ([IO.Path]::GetFullPath($builtResources) -ne $expectedReleaseResources) {
        throw "Refusing to clean an unexpected Tauri release resource path: $builtResources"
    }
    Stop-WorkspaceTauriHosts
    if (Test-Path -LiteralPath $expectedReleaseResources -PathType Container) {
        Remove-Item -LiteralPath $expectedReleaseResources -Recurse -Force
    }
    Invoke-Checked -Label 'Build Tauri release executable' -Action {
        npm run tauri -- build --no-bundle
    }
}
finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $builtExe -PathType Leaf)) {
    throw "Tauri release executable was not produced: $builtExe"
}
if (Test-Path -LiteralPath (Join-Path $builtResources 'modules')) {
    throw 'The host build unexpectedly contains bundled modules.'
}

$resolvedStage = Assert-ArtifactPath $stageRoot
if (Test-Path -LiteralPath $resolvedStage) {
    # The stage is generated output. Its resolved path was checked above and
    # is kept below the repository's ignored artifacts directory.
    Stop-WorkspaceTauriHosts
    Remove-Item -LiteralPath $resolvedStage -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $resolvedStage | Out-Null
Copy-Item -LiteralPath $builtExe -Destination $outputExe -Force
$deviceCli = Join-Path $releaseRoot 'qing-device.exe'
if (-not (Test-Path -LiteralPath $deviceCli -PathType Leaf)) { throw "Device command CLI was not built: $deviceCli" }
Copy-Item -LiteralPath $deviceCli -Destination $stageRoot -Force
# Pin the upstream Windows distribution, including its license and matching server.
$engineArchive = Join-Path $artifactsDirectory 'scrcpy-win64-v5.1.zip'
if (-not (Test-Path -LiteralPath $engineArchive)) {
    Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/Genymobile/scrcpy/releases/download/v5.1/scrcpy-win64-v5.1.zip' -OutFile $engineArchive
}
if ((Get-FileHash -LiteralPath $engineArchive -Algorithm SHA256).Hash -ne 'c605b06a5875f54dcceecc499dcee0eca0e3102ecfacf738660c12dbcbdc78d4') {
    throw 'Invalid scrcpy release archive. Remove the cached archive and rebuild.'
}
Expand-Archive -LiteralPath $engineArchive -DestinationPath $stageRoot
Rename-Item -LiteralPath (Join-Path $stageRoot 'scrcpy-win64-v5.1') -NewName 'remote-engine'
& (Join-Path $PSScriptRoot 'remote-ime/build.ps1') -Engine (Join-Path $stageRoot 'remote-engine')
Copy-Item -LiteralPath (Join-Path $appRoot 'THIRD_PARTY_NOTICES.md') -Destination $stageRoot -Force
Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSE') -Destination $stageRoot -Force

$sourceCommit = (& git -C $repoRoot rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($sourceCommit)) {
    throw 'Unable to resolve the source commit for the portable manifest.'
}
$sourceDirty = @(& git -C $repoRoot status --porcelain --untracked-files=normal).Count -gt 0
$manifest = [ordered]@{
    schemaVersion = 1
    productName = 'QingToolbox'
    distribution = $Distribution
    version = $version
    backend = 'rust'
    framework = 'tauri-2'
    frontend = 'vue-3'
    buildProfile = 'release'
    target = 'x86_64-pc-windows-msvc'
    runtime = 'WebView2 (system)'
    sourceCommit = $sourceCommit
    sourceDirty = $sourceDirty
    executable = 'QingToolbox.exe'
    files = @(Get-PortableFiles -Root $stageRoot)
    generatedAtUtc = [DateTime]::UtcNow.ToString('o')
}
$manifestPath = Join-Path $stageRoot 'portable-manifest.json'
$manifestJson = $manifest | ConvertTo-Json -Depth 8
# Set-Content -Encoding utf8 emits a BOM in Windows PowerShell 5, unlike PS 7.
# Keep generated JSON bytes identical across both runtimes.
[IO.File]::WriteAllText($manifestPath, $manifestJson, [Text.UTF8Encoding]::new($false))
if ($Distribution -eq 'production' -and $stageRoot -eq (Join-Path $repoRoot 'artifacts\tauri-production\QingToolbox')) {
    & node $cacheScript save host $buildFingerprint
    if ($LASTEXITCODE -ne 0) { throw 'Cannot save the development build cache.' }
}

if ($Zip) {
    $zipPath = Assert-ArtifactPath (Join-Path $artifactRoot ("QingToolbox-tauri-$version-win-x64-portable.zip"))
    if (Test-Path -LiteralPath $zipPath -PathType Leaf) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path (Join-Path $stageRoot '*') -DestinationPath $zipPath -CompressionLevel Optimal
    Write-Host "Portable archive: $zipPath"
}

if ($Smoke) {
    Invoke-Checked -Label 'Smoke portable Tauri host' -Action {
        & (Join-Path $repoRoot 'scripts\smoke-tauri-host.ps1') -ExecutablePath $outputExe
    }
}

Write-Host "`nTauri portable package prepared."
Write-Host "Directory: $stageRoot"
Write-Host "Executable SHA256: $((Get-FileHash -LiteralPath $outputExe -Algorithm SHA256).Hash)"
Write-Host "Manifest: $manifestPath"
