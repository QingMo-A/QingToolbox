[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'module-sources.ps1')
$source = Resolve-QingModuleSource -Scope passwordnotes
& (Join-Path $source 'build.ps1') -QingToolboxHostRoot ([IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..')))
if ($LASTEXITCODE -ne 0) { throw 'Password Notes build failed.' }
