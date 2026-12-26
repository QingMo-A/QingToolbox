[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$ExecutablePath,
    [switch]$CheckCodex,
    [switch]$CodexWithoutPath,
    [switch]$CheckNativeClick,
    [string]$CaptureDirectory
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
$psi.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
$psi.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
$psi.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
$psi.EnvironmentVariables['QINGTOOLBOX_MODULE_ID'] = $moduleId
$psi.EnvironmentVariables['QINGTOOLBOX_MODULE_NONCE'] = $nonce
if ($CodexWithoutPath) {
    if (-not $CheckCodex) { throw 'CodexWithoutPath requires CheckCodex.' }
    # Reproduce Explorer/BAT inheritance rather than borrowing Codex's PATH.
    $psi.EnvironmentVariables['PATH'] = Join-Path $env:SystemRoot 'System32'
    $psi.EnvironmentVariables.Remove('QINGTOOLBOX_CODEX_PATH')
}
# The smoke test runs the binary outside the host, so it must point at a
# writable state directory rather than expecting the host to supply one.
$stateRoot = Join-Path ([IO.Path]::GetTempPath()) ("qing-liveactivity-smoke-" + [Guid]::NewGuid().ToString('N'))
$psi.EnvironmentVariables['QINGTOOLBOX_MODULE_DATA_DIR'] = $stateRoot

$process = [Diagnostics.Process]::new()
$process.StartInfo = $psi

if (-not ('QingIslandSmokeNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class QingIslandSmokeNative {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point point);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
  [DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, uint attribute, out int value, uint size);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr CreateWindowExW(uint ex, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
  [DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int command);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
  [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
  [DllImport("user32.dll")] public static extern int FillRect(IntPtr dc, ref Rect rect, IntPtr brush);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateSolidBrush(uint color);
  [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr obj);
}
'@
}
$foreground = [QingIslandSmokeNative]::GetForegroundWindow()

function Capture-Island([object]$State, [string]$Name) {
    if ([string]::IsNullOrWhiteSpace($CaptureDirectory)) { return }
    # Frosted deliberately excludes itself from system capture. Its real
    # composition is checked by the opt-in native renderer integration test.
    if ($State.payload.overlay.material -eq 'frosted') {
        Write-Host 'Glass excludes itself from screenshots; use the native renderer test for its controlled composition image.'
        return
    }
    Add-Type -AssemblyName System.Drawing
    New-Item -ItemType Directory -Path $CaptureDirectory -Force | Out-Null
    $window = [IntPtr]([long]$State.payload.overlay.hwnd)
    $rect = [QingIslandSmokeNative+Rect]::new()
    $null = [QingIslandSmokeNative]::GetWindowRect($window,[ref]$rect)
    $width = $rect.Right - $rect.Left; $height = $rect.Bottom - $rect.Top
    # Controlled stripes behind only our island distinguish translucent from
    # local blur without capturing another application's content.
    $pad = 128
    $backdrop = [QingIslandSmokeNative]::CreateWindowExW(134217864,'STATIC','',2147483648,$rect.Left - $pad,$rect.Top - $pad,$width + 2*$pad,$height + 2*$pad,[IntPtr]::Zero,[IntPtr]::Zero,[IntPtr]::Zero,[IntPtr]::Zero)
    $bitmap = [Drawing.Bitmap]::new($width,$height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        if ($backdrop -ne [IntPtr]::Zero) {
            $null = [QingIslandSmokeNative]::SetWindowPos($backdrop,$window,$rect.Left - $pad,$rect.Top - $pad,$width + 2*$pad,$height + 2*$pad,16)
            $null = [QingIslandSmokeNative]::ShowWindow($backdrop,4)
            $dc = [QingIslandSmokeNative]::GetDC($backdrop)
            try {
                for ($x = 0; $x -lt $width + 2*$pad; $x += 6) {
                    $color = if ($x % 12 -eq 0) { if ($x -lt $pad + $width / 2) { 0xB878EA } else { 0xD7C450 } } else { 0x302820 }
                    $brush = [QingIslandSmokeNative]::CreateSolidBrush([uint32]$color)
                    $stripe = [QingIslandSmokeNative+Rect]::new(); $stripe.Left=$x; $stripe.Right=$x+6; $stripe.Bottom=$height+2*$pad
                    try { $null = [QingIslandSmokeNative]::FillRect($dc,[ref]$stripe,$brush) } finally { $null = [QingIslandSmokeNative]::DeleteObject($brush) }
                }
            } finally { $null = [QingIslandSmokeNative]::ReleaseDC($backdrop,$dc) }
        }
        Start-Sleep -Milliseconds 150
        $graphics.CopyFromScreen($rect.Left,$rect.Top,0,0,$bitmap.Size)
        $bitmap.Save((Join-Path $CaptureDirectory $Name),[Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose(); $bitmap.Dispose()
        if ($backdrop -ne [IntPtr]::Zero) { $null = [QingIslandSmokeNative]::DestroyWindow($backdrop) }
    }
}

function Read-Frame([Diagnostics.Process]$Child, [string]$Label) {
    $task = $Child.StandardOutput.ReadLineAsync()
    if (-not $task.Wait(5000)) { throw "Timed out waiting for Live Activity $Label response." }
    if ($task.IsFaulted -or $null -eq $task.Result) { throw "Live Activity closed stdout before the $Label response." }
    try {
        $value = $task.Result | ConvertFrom-Json
        if (-not $value.PSObject.Properties['error']) { $value | Add-Member -NotePropertyName error -NotePropertyValue $null }
        return $value
    } catch { throw "Live Activity returned invalid JSON for $Label response." }
}

function Send-Frame([Diagnostics.Process]$Child, [hashtable]$Frame, [string]$Label) {
    $Child.StandardInput.WriteLine(($Frame | ConvertTo-Json -Compress -Depth 20))
    $Child.StandardInput.Flush()
    return Read-Frame $Child $Label
}

function Invoke-Module([Diagnostics.Process]$Child, [string]$Method, [hashtable]$Payload, [string]$Label) {
    return Send-Frame $Child @{ protocolVersion = 1; messageType = 'module.invoke.request'; requestId = "$Label-smoke"; payload = @{ method = $Method; payload = $Payload } } $Label
}

function Test-NativeClockClick([Diagnostics.Process]$Child) {
    # Opt-in only: actual native input is needed to exercise the window callback
    # and resize drawing. All clicks must stay on this isolated module's HWND.
    $saved = Invoke-Module $Child 'getState' @{} 'click-saved-settings'
    $cursor = [QingIslandSmokeNative+Point]::new()
    if (-not [QingIslandSmokeNative]::GetCursorPos([ref]$cursor)) { throw 'Cannot save cursor position for native click probe.' }
    try {
        foreach ($material in @('solid','translucent','frosted')) {
            foreach ($anchor in @('topCenter','bottomCenter')) {
                $null = Invoke-Module $Child 'setSettings' @{ showClock=$true; customText=''; surfaceStyle=$material; anchor=$anchor; scale=1.0 } 'clock-click-settings'
                Start-Sleep -Milliseconds 220
                $native = Invoke-Module $Child 'getState' @{} 'clock-click-ready'
                $window = [IntPtr]([long]$native.payload.overlay.hwnd)
                $owner = [uint32]0
                $null = [QingIslandSmokeNative]::GetWindowThreadProcessId($window,[ref]$owner)
                if ($owner -ne $Child.Id -or -not $native.payload.overlay.visible) { throw 'Refusing to click a window not owned by the probe.' }
                $b = $native.payload.overlay.bounds
                $null = [QingIslandSmokeNative]::SetCursorPos([int]($b.x+$b.width/3),[int]($b.y+$b.height/2))
                Start-Sleep -Milliseconds 220
                $hover = Invoke-Module $Child 'getState' @{} 'clock-click-hover'
                $b = $hover.payload.overlay.bounds
                $null = [QingIslandSmokeNative]::SetCursorPos([int]($b.x+$b.width/3),[int]($b.y+10))
                Start-Sleep -Milliseconds 60
                # Recheck ownership and rounded hit region before injecting input.
                $null = [QingIslandSmokeNative]::GetWindowThreadProcessId($window,[ref]$owner)
                $point = [QingIslandSmokeNative+Point]::new()
                $null = [QingIslandSmokeNative]::GetCursorPos([ref]$point)
                $coordinates = (($point.Y -band 65535) -shl 16) -bor ($point.X -band 65535)
                $hit = [IntPtr]::Zero
                $responded = [QingIslandSmokeNative]::SendMessageTimeoutW($window,0x84,[IntPtr]::Zero,[IntPtr]$coordinates,2,1000,[ref]$hit)
                if ($owner -ne $Child.Id -or $responded -eq [IntPtr]::Zero -or $hit.ToInt64() -ne 1 -or [QingIslandSmokeNative]::WindowFromPoint($point) -ne $window) { throw 'Native click target is not an interactive part of the probe.' }
                [QingIslandSmokeNative]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
                [QingIslandSmokeNative]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
                Start-Sleep -Milliseconds 300
                $expanded = Invoke-Module $Child 'getState' @{} 'clock-click-expanded'
                if ($null -ne $expanded.error -or $expanded.payload.overlay.state -ne 'expanded' -or $Child.HasExited) { throw 'Clock-only island did not survive native click expansion.' }
                if ($expanded.payload.island.ambient.text -ne '') { throw 'Click regression did not exercise empty custom text.' }
                Start-Sleep -Milliseconds 180
                $stillExpanded = Invoke-Module $Child 'getState' @{} 'clock-click-still-alive'
                if ($stillExpanded.payload.overlay.state -ne 'expanded') { throw 'Native expansion unexpectedly collapsed.' }
                $null = [QingIslandSmokeNative]::SetCursorPos($cursor.X,$cursor.Y)
                Start-Sleep -Milliseconds 200
            }
        }
        Write-Host 'Clock-only native click regression passed: 3 materials, top/bottom anchors, empty custom text.'
    } finally {
        $null = [QingIslandSmokeNative]::SetCursorPos($cursor.X,$cursor.Y)
        if (-not $Child.HasExited) {
            $s = $saved.payload.settings
            $null = Invoke-Module $Child 'setSettings' @{ showClock=$s.showClock; customText=$s.customText; surfaceStyle=$s.surfaceStyle; anchor=$s.anchor; scale=$s.scale } 'click-restore-settings'
        }
    }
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
    if ($state.payload.active -or $state.payload.overlay.hwnd -ne 0) { throw 'Loading must not enable background work or create a window.' }
    $beforeEnable = Invoke-Module $process 'emitMockActivity' @{ scenario = 'working' } 'before-enable'
    if ($beforeEnable.error.code -ne 'inactive') { throw 'Inactive module accepted background activity.' }
    $null = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.lifecycle.request'; requestId = 'enable-smoke'; payload = @{ active = $true } } 'enable'

    # The island's visibility depends on the fullscreen policy, and the smoke
    # test cannot control what window happens to be in the foreground on the
    # machine running it. Pin the policy to 'always' so the content assertions
    # below are deterministic, then exercise the policy itself on its own.
    # Keep real account display out of deterministic Mock geometry assertions;
    # hiding it must not disable automatic acquisition.
    $pinned = Invoke-Module $process 'setSettings' @{ enabled = $true; fullscreenPolicy = 'always'; showClock = $false; showCodexData = $false } 'pin-fullscreen-policy'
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
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    do {
        Start-Sleep -Milliseconds 30
        $native = Invoke-Module $process 'getState' @{} 'native-visible'
    } while (-not $native.payload.overlay.visible -and [DateTime]::UtcNow -lt $deadline)
    if (-not $native.payload.overlay.visible -or $native.payload.overlay.renderCount -lt 1) { throw 'Native surface was never presented.' }
    $hwnd = [IntPtr]([long]$native.payload.overlay.hwnd)
    if (-not [QingIslandSmokeNative]::IsWindowVisible($hwnd)) { throw 'Reported island is not a visible HWND.' }
    $styles = [QingIslandSmokeNative]::GetWindowLongPtr($hwnd, -20).ToInt64()
    foreach ($flag in @(0x8, 0x80, 0x80000, 0x8000000)) {
        if (($styles -band $flag) -ne $flag) { throw 'Island lacks topmost, tool-window, layered, or no-activate style.' }
    }
    if ([QingIslandSmokeNative]::GetForegroundWindow() -ne $foreground) { throw 'Island stole foreground focus.' }
    Start-Sleep -Milliseconds 200
    $bounds = [QingIslandSmokeNative+Rect]::new()
    $null = [QingIslandSmokeNative]::GetWindowRect($hwnd, [ref]$bounds)
    $corner = (($bounds.Top -band 65535) -shl 16) -bor ($bounds.Left -band 65535)
    $hit = [IntPtr]::Zero
    if ([QingIslandSmokeNative]::SendMessageTimeoutW($hwnd, 0x84, [IntPtr]::Zero, [IntPtr]$corner, 2, 1000, [ref]$hit) -eq [IntPtr]::Zero) { throw 'Window message loop did not respond.' }
    if ($hit.ToInt64() -ne -1) { throw 'Transparent rounded corner swallowed a desktop click.' }
    if (-not [string]::IsNullOrWhiteSpace($CaptureDirectory)) {
        Add-Type -AssemblyName System.Drawing
        New-Item -ItemType Directory -Path $CaptureDirectory -Force | Out-Null
        $bitmap = [Drawing.Bitmap]::new(($bounds.Right - $bounds.Left), ($bounds.Bottom - $bounds.Top))
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $graphics.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bitmap.Size)
            $bitmap.Save((Join-Path $CaptureDirectory 'native-compact.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $graphics.Dispose(); $bitmap.Dispose() }
    }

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
    $afterDisable = Invoke-Module $process 'getState' @{} 'after-disable'
    if ($afterDisable.payload.active -or $afterDisable.payload.island.state -ne 'dormant') { throw 'Disable did not stop the module.' }
    $blocked = Invoke-Module $process 'emitMockActivity' @{ scenario = 'working' } 'disabled-emit'
    if ($blocked.error.code -ne 'inactive') { throw 'Disabled module still accepted activity.' }
    # Going inactive must not stop the process; a reactivation has to still work.
    $reactivated = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.lifecycle.request'; requestId = 'lifecycle-resume'; payload = @{ active = $true } } 'lifecycle-resume'
    if ($reactivated.payload.active -ne $true) { throw 'Live Activity did not accept reactivation.' }
    $afterLifecycle = Invoke-Module $process 'getState' @{} 'state-after-lifecycle'
    if ($null -ne $afterLifecycle.error) { throw 'Live Activity stopped answering invocations after a lifecycle change.' }
    $resumed = Invoke-Module $process 'emitMockActivity' @{ scenario = 'working' } 'resumed-emit'
    if ($resumed.payload.counts.activities -ne 1) { throw 'Re-enable did not restore provider operation in the same process.' }
    $null = Invoke-Module $process 'clearActivities' @{} 'final-clear'
    Start-Sleep -Milliseconds 200
    $idle = Invoke-Module $process 'getState' @{} 'idle-first'
    Start-Sleep -Milliseconds 1300
    $stillIdle = Invoke-Module $process 'getState' @{} 'idle-second'
    if ($stillIdle.payload.counts.activities -ne 0 -or $stillIdle.payload.overlay.visible -or $stillIdle.payload.overlay.renderCount -ne $idle.payload.overlay.renderCount) { throw 'Clear resurrected mock activities or kept repainting an idle surface.' }

    # Terminal snapshots must expire through the real background scheduler,
    # not only in pure broker tests, and must not reappear on the next poll.
    $null = Invoke-Module $process 'emitMockActivity' @{ scenario = 'success' } 'terminal-emit'
    $deadline = [DateTime]::UtcNow.AddSeconds(7)
    do {
        Start-Sleep -Milliseconds 150
        $expired = Invoke-Module $process 'getState' @{} 'terminal-state'
    } while (($expired.payload.counts.activities -ne 0 -or $expired.payload.overlay.visible) -and [DateTime]::UtcNow -lt $deadline)
    if ($expired.payload.counts.activities -ne 0 -or $expired.payload.overlay.visible) { throw 'Terminal activity never retired from the native surface.' }
    Start-Sleep -Milliseconds 1100
    $terminalIdle = Invoke-Module $process 'getState' @{} 'terminal-idle'
    if ($terminalIdle.payload.counts.activities -ne 0 -or $terminalIdle.payload.overlay.renderCount -ne $expired.payload.overlay.renderCount) { throw 'Completed mock activity resurrected or kept the renderer active.' }

    # --- resident content and native materials --------------------------
    $clockOn = Invoke-Module $process 'setSettings' @{ showClock=$true; customText='专注当下'; fullscreenPolicy='always'; scale=1.0; anchor='topCenter' } 'clock-on'
    if ($null -ne $clockOn.error) { throw "Clock settings failed: $($clockOn.error.message)" }
    Start-Sleep -Milliseconds 400
    $clock = Invoke-Module $process 'getState' @{} 'clock-first'
    if ($null -eq $clock.payload.island.ambient) { throw "No ambient content after enabling clock: $($clock.payload.settings | ConvertTo-Json -Compress)" }
    if ($clock.payload.counts.activities -ne 0 -or $clock.payload.island.ambient.clock -notmatch '^\d{2}:\d{2}$' -or -not $clock.payload.overlay.visible) { throw 'Clock/text did not display independently of tasks.' }
    Start-Sleep -Milliseconds 1100
    $minute = Invoke-Module $process 'getState' @{} 'clock-minute'
    if ($minute.payload.island.ambient.clock -eq $clock.payload.island.ambient.clock -and $minute.payload.overlay.renderCount -ne $clock.payload.overlay.renderCount) { throw 'Minute clock kept repainting unchanged content.' }
    $null = Invoke-Module $process 'setSettings' @{ showSeconds=$true; clock24Hour=$false } 'clock-seconds'
    Start-Sleep -Milliseconds 150
    $seconds = Invoke-Module $process 'getState' @{} 'clock-seconds-state'
    if ($seconds.payload.island.ambient.clock -notmatch '^\d{1,2}:\d{2}:\d{2} (AM|PM)$') { throw '12-hour/second clock formatting failed.' }
    $null = Invoke-Module $process 'setSettings' @{ showSeconds=$false; clock24Hour=$true } 'clock-normal'
    foreach ($material in @('solid','translucent','frosted')) {
        $null = Invoke-Module $process 'setSettings' @{ surfaceStyle=$material; backgroundOpacity=0.50 } ('material-' + $material)
        Start-Sleep -Milliseconds 400
        $surface = Invoke-Module $process 'getState' @{} ('surface-' + $material)
        if (-not $surface.payload.overlay.visible -or $surface.payload.counts.activities -ne 0) { throw 'Material switch hid ambient content or created a task.' }
        if ($material -eq 'frosted' -and $surface.payload.overlay.material -eq 'frosted') {
            $value = 0
            if ([QingIslandSmokeNative]::DwmGetWindowAttribute([IntPtr]([long]$surface.payload.overlay.hwnd),38,[ref]$value,4) -ge 0 -and $value -eq 3) { throw 'Frosted mode incorrectly uses activation-dependent Desktop Acrylic.' }
        } elseif ($surface.payload.overlay.material -ne $material -and -not $surface.payload.overlay.materialFallback) { throw 'Material fallback was not reported.' }
        if ([QingIslandSmokeNative]::GetForegroundWindow() -ne $foreground) { throw 'Material switch stole focus.' }
        Capture-Island $surface ('native-clock-' + $material + '.png')
        if ($material -eq 'frosted') {
            Start-Sleep -Milliseconds 1100
            $glass=Invoke-Module $process 'getState' @{} 'glass-metrics'
            if ($glass.payload.overlay.material -eq 'frosted' -and $glass.payload.overlay.glassSamples -le $surface.payload.overlay.glassSamples) { throw 'Visible native glass did not refresh its local background.' }
            Write-Host ("Native glass: {0}; samples: {1}; latest sample: {2} us; fallback: {3}" -f $glass.payload.overlay.material,$glass.payload.overlay.glassSamples,$glass.payload.overlay.glassSampleMicros,$glass.payload.overlay.materialFallback)
        }
    }
    if ($CheckNativeClick) { Test-NativeClockClick $process }
    $color = Invoke-Module $process 'setSettings' @{ backgroundColor=@{r=240;g=232;b=215};surfaceStyle='solid' } 'rgb-light'
    if ($color.error -or $color.payload.settings.backgroundColor.r -ne 240) { throw 'RGB color settings failed.' }
    Start-Sleep -Milliseconds 250
    $rgb = Invoke-Module $process 'getState' @{} 'rgb-state'
    if (-not $rgb.payload.overlay.visible -or $rgb.payload.settings.backgroundColor.b -ne 215) { throw 'RGB update hid the island or lost its color.' }
    Capture-Island $rgb 'native-rgb-light.png'
    $null = Invoke-Module $process 'setSettings' @{ backgroundColor=@{r=21;g=26;b=37};surfaceStyle='frosted' } 'rgb-reset'
    $null = Invoke-Module $process 'setSettings' @{ showClock=$false } 'text-only'
    $textOnly = Invoke-Module $process 'getState' @{} 'text-only-state'
    if ($textOnly.payload.island.ambient.text -ne '专注当下' -or $textOnly.payload.island.ambient.clock) { throw 'Custom text wrongly requires clock display.' }
    $null = Invoke-Module $process 'setSettings' @{ customText='' } 'ambient-clear'
    Start-Sleep -Milliseconds 150
    $hiddenGlass=Invoke-Module $process 'getState' @{} 'ambient-cleared'
    if ($hiddenGlass.payload.overlay.visible) { throw 'Removing all resident content did not hide the island.' }
    Start-Sleep -Milliseconds 1100
    $hiddenAfter=Invoke-Module $process 'getState' @{} 'glass-hidden'
    if ($hiddenAfter.payload.overlay.glassSamples -ne $hiddenGlass.payload.overlay.glassSamples) { throw 'Hidden glass kept sampling the desktop.' }
    $null = Invoke-Module $process 'setSettings' @{ surfaceStyle='translucent' } 'glass-off'

    if ($CheckCodex) {
        $null = Invoke-Module $process 'setCodexEnabled' @{ enabled = $true } 'codex-enable'
        $deadline = [DateTime]::UtcNow.AddSeconds(12)
        do {
            Start-Sleep -Milliseconds 150
            $codexState = Invoke-Module $process 'getState' @{} 'codex-state'
            $provider = @($codexState.payload.providers | Where-Object { $_.kind -eq 'codex' })[0]
        } while ($provider.health -notin @('connected', 'unavailable') -and [DateTime]::UtcNow -lt $deadline)
        if ($provider.health -ne 'connected') { throw "Managed Codex probe did not connect: $($provider.detail)" }
        Write-Host 'Managed Codex initialization and read-only RPC probe passed (not another desktop session).'
        $null = Invoke-Module $process 'setCodexEnabled' @{ enabled = $false } 'codex-disable'
    }

    # --- shutdown --------------------------------------------------------
    $shutdown = Send-Frame $process @{ protocolVersion = 1; messageType = 'module.shutdown.request'; requestId = 'shutdown-smoke'; payload = @{} } 'shutdown'
    if ($shutdown.messageType -ne 'module.shutdown.response') { throw 'Live Activity shutdown response was invalid.' }
    $process.StandardInput.Close()
    if (-not $process.WaitForExit(5000)) { throw 'Live Activity did not exit after shutdown.' }
    if ($process.ExitCode -ne 0) { throw "Live Activity exited with code $($process.ExitCode)." }

    Write-Host 'Live Activity module smoke test passed.'
}
finally {
    if ($process -and -not $process.HasExited) { try { $process.Kill() } catch {}; try { $null = $process.WaitForExit(1000) } catch {} }
    if ($process) { $process.Dispose() }
    $tempPrefix = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    $resolvedState = [IO.Path]::GetFullPath($stateRoot)
    if ($resolvedState.StartsWith($tempPrefix, [StringComparison]::OrdinalIgnoreCase) -and (Split-Path -Leaf $resolvedState).StartsWith('qing-liveactivity-smoke-') -and (Test-Path -LiteralPath $resolvedState)) {
        try { Remove-Item -LiteralPath $resolvedState -Recurse -Force } catch {}
    }
}
