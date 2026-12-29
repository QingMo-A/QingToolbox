param([Parameter(Mandatory=$true)][string]$Ffmpeg)
Set-Location "$PSScriptRoot/.."
$ErrorActionPreference='Stop'
$ff=(Resolve-Path -LiteralPath $Ffmpeg).Path
$dir=New-Item -ItemType Directory -Path ../../artifacts/qing-player/track-test -Force
Copy-Item tests/fixtures/film.srt,tests/fixtures/film.en.vtt -Destination $dir -Force
& $ff -v error -nostdin -y -f lavfi -i 'testsrc2=s=320x180:r=24:d=6' -f lavfi -i 'anullsrc=r=48000:cl=stereo:d=6' -i tests/fixtures/film.srt -map 0:v -map 1:a -map 1:a -map 2:s -c:v libx265 -pix_fmt yuv420p10le -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -x265-params 'pools=1:log-level=error:colorprim=9:transfer=16:colormatrix=9:hdr10=1:max-cll=1000,400' -c:a aac -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=zho "$dir/film.mkv"
if($LASTEXITCODE){throw 'fixture failed'}
$env:CARGO_TARGET_DIR="$env:LOCALAPPDATA\QingPlayerBuild"
$env:Path="$(Resolve-Path ../../artifacts/qing-player/build/x64);$env:Path"
$env:QING_TRACK_FIXTURE=(Resolve-Path ../../artifacts/qing-player/track-test/film.mkv).Path
cargo test --offline --locked --release real_tracks -- --ignored --nocapture
if($LASTEXITCODE){throw 'Media track test failed'}

