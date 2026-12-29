$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$dir = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\artifacts\qing-player")
New-Item -ItemType Directory -Path $dir -Force | Out-Null
function FetchPinned($name, $uri, $sha) {
    $file = Join-Path $dir $name
    if (!(Test-Path $file)) {
        curl.exe -fsSL $uri -o $file
        if ($LASTEXITCODE) { throw "Could not download $name" }
    }
    if ((Get-FileHash $file).Hash -ne $sha) { throw "Unexpected digest: $name" }
}
FetchPinned 'mpv.nupkg' 'https://api.nuget.org/v3-flatcontainer/endpne.libmpv.windows/0.41.0/endpne.libmpv.windows.0.41.0.nupkg' '99811FA17D8D14C64C5F35A230D8F77FAAB63AAA85097F67D272F781E677C252'
FetchPinned 'COPYING.LGPL-2.1.txt' 'https://www.gnu.org/licenses/old-licenses/lgpl-2.1.txt' '20E50FE7AAE3E56378EBF0417D9DE904F55A0E61E4DF315333E632A4D3555D95'
tar.exe -xf "$dir\mpv.nupkg" -C $dir build/x64
if ($LASTEXITCODE) { throw 'Unpack failed' }
if (!(Test-Path ../node_modules/.bin/vue-tsc.cmd)) {
    npm.cmd ci --prefix ..
    if ($LASTEXITCODE) { throw 'npm ci failed' }
}
node icons/build.mjs
if ($LASTEXITCODE) { throw 'Icon generation failed' }
../node_modules/.bin/vue-tsc.cmd --noEmit
if ($LASTEXITCODE) { throw 'Typecheck failed' }
../node_modules/.bin/vite.cmd build
if ($LASTEXITCODE) { throw 'Vite failed' }
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\QingPlayerBuild"
cargo build --locked --release
if ($LASTEXITCODE) { throw 'Rust build failed' }
$build = "$env:CARGO_TARGET_DIR\release"
$decoder = Join-Path $build 'libmpv-2.dll'
$pinnedDecoder = Join-Path $dir 'build\x64\libmpv-2.dll'
if (!(Test-Path -LiteralPath $decoder) -or
    (Get-FileHash -LiteralPath $decoder).Hash -ne (Get-FileHash -LiteralPath $pinnedDecoder).Hash) {
    Copy-Item -LiteralPath $pinnedDecoder -Destination $decoder -Force
}

# Share the native file picker's extension list with Inno Setup.
$types = [regex]::Matches((Get-Content src/library.rs -Raw), '\("(video|audio|image)", "([a-z0-9 -]+)"\)')
if ($types.Count -ne 3) { throw 'Unexpected FORMATS declaration' }
$lines = foreach ($type in $types) {
    $label = (Get-Culture).TextInfo.ToTitleCase($type.Groups[1].Value)
    '#expr Prog = "QingPlayer.' + $label + '"'
    '#expr RegisterType'
    foreach ($ext in $type.Groups[2].Value.Split(' ')) {
        '#expr Ext = "' + $ext + '"'
        '#expr Associate'
    }
}
$lines | Set-Content "$build\associations.iss" -Encoding ASCII
$version = (Get-Content tauri.conf.json -Raw -Encoding utf8 | ConvertFrom-Json).version
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" /Q "/DBuildDir=$build" "/DAppVersion=$version" setup.iss
if ($LASTEXITCODE) { throw 'Installer build failed' }
$setup = Get-Item "$dir\QingPlayer-$version-win-x64-setup.exe"
$digest = Get-FileHash $setup
$staging = Join-Path $dir 'distribution\apps\qing.player'
New-Item -ItemType Directory -Path $staging -Force | Out-Null
Copy-Item $setup.FullName $staging -Force
[ordered]@{id='qing.player';version=$version;size=$setup.Length;sha256=$digest.Hash.ToLowerInvariant()} |
    ConvertTo-Json | Set-Content "$staging\latest.json" -Encoding ASCII
$digest | Format-List
