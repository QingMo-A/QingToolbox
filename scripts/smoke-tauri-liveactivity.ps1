[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$ExecutablePath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$resolved = [IO.Path]::GetFullPath($ExecutablePath)
if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) { throw "Live Activity executable was not found: $resolved" }

$moduleId = 'qing.liveactivity'
$nonce = 'liveactivity-smoke-' + [Guid]::NewGuid().ToString('N')
$psi = [Diagnostics.ProcessStartInfo]::new()
$psi.FileName = $resolved
$psi.WorkingDirectory = Split-Path -Parent $resolved
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.Environment['QINGTOOLBOX_MODULE_ID'] = $moduleId
$psi.Environment['QINGTOOLBOX_MODULE_NONCE'] = $nonce
# The smoke test runs the binary outside the host, so it must point at a
# writable state directory rather than expecting the host to supply one.
$stateRoot = Join-Path ([IO.Path]::GetTempPath()) ("qing-liveactivity-smoke-" + [Guid]::NewGuid().ToString('N'))
$psi.Environment['QINGTOOLBOX_MODULE_DATA_DIR'] = $stateRoot

$process = [Diagnostics.Process]::new()
$process.StartInfo = $psi

function Read-Frame([Diagnostics.Process]$Child, [string]$Label) {
    $task = $Child.StandardOutput.ReadLineAsync()
    if (-not $task.Wait(5000)) { throw "Timed out waiting for Live Activity $Label response." }
    if ($task.IsFaulted -or $null -eq $task.Result) { throw "Live Activity closed stdout before the $Label response." }
    try { return $task.Result | ConvertFrom-Json } catch { throw "Live Activity returned invalid JSON for $Label response." }
}

function Send-Frame([Diagnostics.Process]$Child, [hashtable]$Frame, [string]$Label) {
    $Child.StandardInput.WriteLine(($Frame | ConvertTo-Json -Compress -Depth 20))
    $Child.StandardInput.Flush()
    return Read-Frame $Child $Label
}

function Invoke-Module([Diagnostics.Process]$Child, [string]$Method, [hashtable]$Payload, [string]$Label) {
    return Send-Frame $Child @{ protocolVersion = 1; messageType = 'module.invoke.request'; requestId = "$Label-smoke"; payload = @{ method = $Method; payload = $Payload } } $Label
}

try {
    if (-not $process.Start()) { throw 'Unable to start the Live Activity module.' }

    # --- handshake -------------------------------------------------------
    $hello = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.hello.request'; requestId = 'hello-smoke'; payload = @{ moduleId = $moduleId; nonce = $nonce } } 'hello'
    if ($hello.messageType -ne 'module.hello.response') { throw 'Live Activity hello response had the wrong message type.' }
    if ($hello.payload.moduleId -ne $moduleId -or $hello.payload.nonce -ne $nonce) { throw 'Live Activity hello response did not satisfy the nonce-bound protocol contract.' }
    if ($hello.payload.protocolVersion -ne 1 -or $hello.payload.lifecycleVersion -ne 1) { throw 'Live Activity advertised an unexpected protocol or lifecycle version.' }

    # --- getState --------------------------------------------------------
    $state = Invoke-Module $process 'getState' @{} 'getState'
    if ($null -ne $state.error) { throw "Live Activity getState failed: $($state.error.message)" }
    if ($null -eq $state.payload.settings -or $null -eq $state.payload.island -or $null -eq $state.payload.providers) { throw 'Live Activity getState response was missing a required section.' }
    if ($state.payload.island.state -ne 'dormant') { throw "Live Activity should report a dormant island when idle, got '$($state.payload.island.state)'." }
    $providerKinds = @($state.payload.providers | ForEach-Object { $_.kind })
    if ($providerKinds -notcontains 'mock' -or $providerKinds -notcontains 'codex') { throw "Live Activity did not report both declared providers; got: $($providerKinds -join ', ')." }

    # The island's visibility depends on the fullscreen policy, and the smoke
    # test cannot control what window happens to be in the foreground on the
    # machine running it. Pin the policy to 'always' so the content assertions
    # below are deterministic, then exercise the policy itself on its own.
    $pinned = Invoke-Module $process 'setSettings' @{ fullscreenPolicy = 'always' } 'pin-fullscreen-policy'
    if ($null -ne $pinned.error) { throw "Live Activity rejected the fullscreen policy pin: $($pinned.error.message)" }
    if ($pinned.payload.settings.fullscreenPolicy -ne 'always') { throw 'Live Activity did not apply the fullscreen policy pin.' }
    if ($pinned.payload.island.suppressed) { throw 'Live Activity suppressed the island even though the policy is always-show.' }

    # --- mock activity creation and state transition ---------------------
    $emitted = Invoke-Module $process 'emitMockActivity' @{ scenario = 'waiting' } 'emit-mock'
    if ($null -ne $emitted.error) { throw "Live Activity could not create a mock activity: $($emitted.error.message)" }
    if ($emitted.payload.counts.activities -ne 1) { throw "Live Activity created $($emitted.payload.counts.activities) activities, expected 1." }
    if ($emitted.payload.island.focus.state -ne 'waiting') { throw "Live Activity did not surface the waiting state, got '$($emitted.payload.island.focus.state)'." }
    # A waiting activity outranks the others, so the island must be interactive.
    if ($emitted.payload.island.state -eq 'dormant') { throw 'Live Activity stayed dormant with an active task.' }

    $progress = Invoke-Module $process 'emitMockActivity' @{ scenario = 'progress' } 'emit-progress'
    if ($progress.payload.counts.activities -ne 2) { throw 'Live Activity did not keep both mock activities.' }
    # A waiting activity outranks a running one, so the focus must not change.
    if ($progress.payload.island.focus.state -ne 'waiting') { throw 'Live Activity let a running task outrank one that needs the user.' }

    # --- rejections ------------------------------------------------------
    $badScenario = Invoke-Module $process 'emitMockActivity' @{ scenario = 'nonsense' } 'bad-scenario'
    if ($null -eq $badScenario.error -or $badScenario.error.code -ne 'invalid_payload') { throw 'Live Activity accepted an unknown mock scenario.' }
    $badSettings = Invoke-Module $process 'setSettings' @{ turnItToEleven = $true } 'bad-settings'
    if ($null -eq $badSettings.error -or $badSettings.error.code -ne 'invalid_payload') { throw 'Live Activity accepted an unknown settings field.' }
    $badMethod = Invoke-Module $process 'launchTheMissiles' @{} 'bad-method'
    if ($null -eq $badMethod.error -or $badMethod.error.code -ne 'unknown_method') { throw 'Live Activity accepted an undeclared operation.' }

    # --- settings round trip --------------------------------------------
    $patched = Invoke-Module $process 'setSettings' @{ anchor = 'bottomCenter'; scale = 1.25; fullscreenPolicy = 'important' } 'set-settings'
    if ($null -ne $patched.error) { throw "Live Activity rejected a valid settings patch: $($patched.error.message)" }
    if ($patched.payload.settings.anchor -ne 'bottomCenter' -or $patched.payload.settings.scale -ne 1.25 -or $patched.payload.settings.fullscreenPolicy -ne 'important') { throw 'Live Activity did not apply the settings patch.' }
    if (-not (Test-Path -LiteralPath (Join-Path $stateRoot 'settings.json') -PathType Leaf)) { throw 'Live Activity did not persist its settings file.' }

    # --- out-of-range settings are clamped, never fatal ------------------
    $clamped = Invoke-Module $process 'setSettings' @{ scale = 9000 } 'clamp-settings'
    if ($null -ne $clamped.error) { throw "Live Activity treated an out-of-range value as fatal: $($clamped.error.message)" }
    if ($clamped.payload.settings.scale -ne 1.5) { throw "Live Activity did not clamp the scale, got $($clamped.payload.settings.scale)." }

    # --- diagnostics -----------------------------------------------------
    $diagnostics = Invoke-Module $process 'readDiagnostics' @{} 'read-diagnostics'
    if ($null -eq $diagnostics.payload.entries) { throw 'Live Activity returned no diagnostics entries array.' }
    if ($diagnostics.payload.totalRecorded -lt 1) { throw 'Live Activity recorded no diagnostics during the smoke test.' }

    # --- clearing --------------------------------------------------------
    $cleared = Invoke-Module $process 'clearActivities' @{} 'clear-activities'
    if ($cleared.payload.counts.activities -ne 0) { throw 'Live Activity did not clear its activities.' }
    if ($cleared.payload.island.state -ne 'dormant') { throw 'Live Activity kept an island alive with no activities.' }

    # --- preview does not disturb real state -----------------------------
    $preview = Invoke-Module $process 'previewIsland' @{ scenario = 'working' } 'preview'
    if ($null -ne $preview.error) { throw "Live Activity could not start a preview: $($preview.error.message)" }
    if (-not $preview.payload.island.previewActive) { throw 'Live Activity did not report an active preview.' }
    if ($preview.payload.counts.activities -ne 0) { throw 'Live Activity let a preview create real activities.' }
    $dismissed = Invoke-Module $process 'dismissPreview' @{} 'dismiss-preview'
    if ($dismissed.payload.island.previewActive) { throw 'Live Activity did not end the preview.' }
    if ($dismissed.payload.counts.activities -ne 0) { throw 'Live Activity let a dismissed preview leave activities behind.' }

    # --- lifecycle -------------------------------------------------------
    $inactive = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.lifecycle.request'; requestId = 'lifecycle-smoke'; payload = @{ active = $false } } 'lifecycle'
    if ($inactive.messageType -ne 'module.lifecycle.response' -or $inactive.payload.active -ne $false) { throw 'Live Activity lifecycle response was invalid.' }
    # Going inactive must not stop the process; a reactivation has to still work.
    $reactivated = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.lifecycle.request'; requestId = 'lifecycle-resume'; payload = @{ active = $true } } 'lifecycle-resume'
    if ($reactivated.payload.active -ne $true) { throw 'Live Activity did not accept reactivation.' }
    $afterLifecycle = Invoke-Module $process 'getState' @{} 'state-after-lifecycle'
    if ($null -ne $afterLifecycle.error) { throw 'Live Activity stopped answering invocations after a lifecycle change.' }

    # --- shutdown --------------------------------------------------------
    $shutdown = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.shutdown.request'; requestId = 'shutdown-smoke'; payload = @{} } 'shutdown'
    if ($shutdown.messageType -ne 'module.shutdown.response') { throw 'Live Activity shutdown response was invalid.' }
    $process.StandardInput.Close()
    if (-not $process.WaitForExit(5000)) { throw 'Live Activity did not exit after shutdown.' }
    if ($process.ExitCode -ne 0) { throw "Live Activity exited with code $($process.ExitCode)." }

    Write-Host 'Live Activity module smoke test passed.'
}
finally {
    if ($process -and -not $process.HasExited) { try { $process.Kill() } catch {}; try { $process.WaitForExit(1000) } catch {} }
    if ($process) { $process.Dispose() }
    if (Test-Path -LiteralPath $stateRoot) { try { Remove-Item -LiteralPath $stateRoot -Recurse -Force } catch {} }
}
