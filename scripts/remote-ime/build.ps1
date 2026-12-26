# Rebuild only the Windows client. Keep the verified upstream DLLs and Android server.
param([Parameter(Mandatory=$true)][string]$Engine)
$ErrorActionPreference='Stop'
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
$Engine = (Resolve-Path $Engine).Path
$cache = "$repo/artifacts/ime-src"
$zig = "$repo/artifacts/ime-zig/ziglang/zig.exe"
function Check([string]$step) { if ($LASTEXITCODE) { throw "$step failed: $LASTEXITCODE" } }
function Fetch($path,$url,$hash) {
    if (!(Test-Path $path)) { Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $path }
    if ((Get-FileHash $path).Hash -ne $hash) { throw "Unexpected archive: $path" }
}
New-Item -ItemType Directory -Force $cache | Out-Null
if (!(Test-Path $zig)) {
    & python -m pip install --only-binary=:all: --target "$repo/artifacts/ime-zig" ziglang==0.14.1
    Check 'Zig'
}
$sourceZip = "$repo/artifacts/scrcpy-5.1-src.zip"
Fetch $sourceZip 'https://codeload.github.com/Genymobile/scrcpy/zip/refs/tags/v5.1' '50C1BA18BACFB820315E3D16DA8988B2ACA049836100BB79BDA64F588E022AF9'
Fetch "$cache/p0.tar" 'https://codeload.github.com/libsdl-org/SDL/tar.gz/refs/tags/release-3.4.22' '57F2E10625FCC9190E3393D1C28DC9162E86C72414C50FFF679D3E3C3519C349'
Fetch "$cache/p1.tar" 'https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz' '1A4D394AE63D190A526CD052EB4415C156B5C5E2DF37EFAB41A7DE0B8FDE2433'
$src = "$cache/scrcpy-5.1/app/src"
$ff = "$cache/ffmpeg-9.1"
$sdl = "$cache/SDL-release-3.4.22/include"
$bin = "$cache/build"
New-Item -ItemType Directory -Force $bin | Out-Null
$vswhere = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$tools = (Get-ChildItem "$vs/VC/Tools/MSVC/*/bin/Hostx64/x64/lib.exe" | Sort-Object FullName | Select-Object -Last 1).DirectoryName
if (!$tools) { throw 'MSVC x64 tools required' }
Push-Location $repo
try {
    tar -xf $sourceZip -C $cache scrcpy-5.1/app
    Check 'scrcpy extraction'
    git apply --recount --directory=artifacts/ime-src/scrcpy-5.1 scripts/remote-ime/input.patch
    Check 'IME patch'
    git apply --recount --directory=artifacts/ime-src/scrcpy-5.1 scripts/remote-ime/quality.patch
    Check 'Quality menu patch'
    if (!(Select-String -Quiet 'QingToolbox:' "$src/input_manager.c")) { throw 'Patch missing' }
    if (!(Test-Path "$sdl/SDL3/SDL.h")) {
        tar -xf "$cache/p0.tar" -C $cache SDL-release-3.4.22/include
        Check 'SDL extraction'
    }
    if (!(Test-Path "$ff/libswresample/swresample.h")) {
        tar -xf "$cache/p1.tar" -C $cache 'ffmpeg-9.1/libavutil/*.h' 'ffmpeg-9.1/libavcodec/*.h' 'ffmpeg-9.1/libavformat/*.h' 'ffmpeg-9.1/libswresample/*.h'
        Check 'FFmpeg extraction'
    }
    $libs = foreach ($name in 'SDL3','avcodec-63','avformat-63','avutil-61','swresample-7') {
        $exports = & "$tools/dumpbin.exe" /exports "$Engine/$name.dll" | ForEach-Object {
            if ($_ -match '^\s+\d+\s+[0-9a-f]+\s+[0-9a-f]+\s+(\w+)') { $Matches[1] }
        }
        if (!$exports) { throw "No exports: $name" }
        [IO.File]::WriteAllLines("$bin/$name.def",@("LIBRARY $name.dll","EXPORTS") + $exports)
        & "$tools/lib.exe" /nologo /machine:x64 "/def:$bin/$name.def" "/out:$bin/$name.lib" | Out-Host
        Check $name
        "$bin/$name.lib"
    }
    $sources = [regex]::Matches((Get-Content "$src/../meson.build" -Raw).Split(']')[0],"'(src/[^']+\.c)'") | ForEach-Object { "$src/../" + $_.Groups[1].Value }
    if ($sources.Count -lt 55) { throw 'Incomplete scrcpy sources' }
    $sources += @("$src/sys/win/process.c","$src/sys/win/file.c","$src/util/command.c","$src/interop/interop_d3d11va.c")
    $flags = @('cc','-target','x86_64-windows-gnu','-std=gnu11','-O2','-DNDEBUG','-D_GNU_SOURCE','-D_WIN32_WINNT=0x0a00','-I',$PSScriptRoot,'-I',$sdl,'-I',$ff,'-I',$src)
    $code = [IO.File]::ReadAllText("$src/input_manager.c")
    $code = $code.Replace('#include "input_manager.h"', "#include `"input_manager.h`"`n#include <SDL3/SDL.h>`n#include `"direct.h`"")
    $code = $code.Replace('if (shift || im->legacy_paste) {', 'if (qt_direct_paste()) return; if (shift || im->legacy_paste) {')
    [IO.File]::WriteAllText("$src/input_manager.c", $code)
    $begin = $code.IndexOf('sc_input_manager_process_text_input(')
    $end = $code.IndexOf('static bool', $begin)
    [IO.File]::WriteAllText("$bin/ime-handler.inc", "static void " + $code.Substring($begin,$end-$begin))
    & $zig @flags -I $bin "$PSScriptRoot/ime-test.c" "$bin/SDL3.lib" -o "$bin/ime-test.exe"
    Check 'IME test compilation'
    $env:PATH = "$Engine;$env:PATH"
    $testOutput = & "$bin/ime-test.exe"
    Check 'IME test'
    if ($testOutput -notcontains 'test:e4b8ade69687f09f8c99') { throw 'Direct input encoding mismatch' }
    & $zig @flags @sources @libs -lws2_32 -lole32 -luuid -lshell32 -lcomctl32 -luser32 -lgdi32 -ldwmapi -o "$bin/scrcpy.exe"
    Check 'IME client'
    Copy-Item "$bin/scrcpy.exe" "$Engine/scrcpy.exe" -Force
    & "$Engine/scrcpy.exe" --version
    Check 'IME client smoke'
} finally { Pop-Location }
