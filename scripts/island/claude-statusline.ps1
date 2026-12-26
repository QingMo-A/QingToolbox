# Optional Claude Code statusLine command. Never store the session JSON.
$ErrorActionPreference = 'Stop'
$data = [Console]::In.ReadToEnd() | ConvertFrom-Json
$window = $data.rate_limits.five_hour
if ($null -eq $window.used_percentage) { return }
$used = [double]$window.used_percentage
if ($used -lt 0 -or $used -gt 100) { return }
$quota = @{ used_percentage = $used }
if ($window.resets_at) { $quota.resets_at = [long]$window.resets_at }
$dir = Join-Path $env:LOCALAPPDATA 'QingToolbox'
[IO.Directory]::CreateDirectory($dir) | Out-Null
$summary = @{ rate_limits = @{ five_hour = $quota } } | ConvertTo-Json -Depth 4 -Compress
[IO.File]::WriteAllText((Join-Path $dir 'claude-quota.json'), $summary)
'Claude 5h: {0}% left' -f [Math]::Round(100 - $used, [MidpointRounding]::AwayFromZero)
