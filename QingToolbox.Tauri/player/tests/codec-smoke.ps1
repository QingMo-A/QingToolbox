param([Parameter(Mandatory=$true)][string]$Ffmpeg)
Set-Location "$PSScriptRoot/.."
$ErrorActionPreference='Stop'
$ff=(Resolve-Path -LiteralPath $Ffmpeg).Path
$folder=New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("qing-codecs-"+[guid]::NewGuid()))
function New-Sample($out,$mode,$opts){
$src=if($mode -eq 'video'){'testsrc2=size=160x90:rate=24:duration=1.5'}else{'anullsrc=r=48000:cl=stereo:d=1.5'}
$extra=$opts.Split(' ')
& $ff -hide_banner -loglevel error -nostdin -y -f lavfi -i $src @extra -threads 2 "$folder/$out"
if($LASTEXITCODE){throw $out}
}
New-Sample 'avc.mp4' video '-c:v libx264'
New-Sample 'main10.mkv' video '-c:v libx265 -pix_fmt yuv420p10le -x265-params pools=1:log-level=error'
New-Sample 'vp9.webm' video '-c:v libvpx-vp9 -speed 6'
New-Sample 'av1.ivf' video '-c:v libaom-av1 -cpu-used 8'
New-Sample 'prores.mov' video '-c:v prores_ks -pix_fmt yuv422p10le'
New-Sample 'bluray.mts' video '-c:v mpeg2video -f mpegts'
New-Sample 'stream.h264' video '-c:v libx264 -f h264'
New-Sample 'ogg.ogv' video '-c:v libtheora'
New-Sample 'mpeg4.3gp' video '-c:v mpeg4'
New-Sample 'lossless.mka' audio '-c:a flac'
New-Sample 'apple.m4b' audio '-c:a alac -f mp4'
New-Sample 'pcm.aiff' audio '-c:a pcm_s24be'
New-Sample 'wavpack.wv' audio '-c:a wavpack'
New-Sample 'studio.tta' audio '-c:a tta'
New-Sample 'opus.weba' audio '-c:a libopus -f webm'
New-Sample 'digital.ac3' audio '-c:a ac3'
New-Sample 'enhanced.eac3' audio '-c:a eac3'
New-Sample 'surround.dts' audio '-c:a dca -strict -2'
New-Sample 'hd.thd' audio '-c:a truehd -strict -2 -f truehd'
New-Sample 'podcast.adts' audio '-c:a aac -f adts'

$env:QING_CODEC_SAMPLES=$folder.FullName
$env:CARGO_TARGET_DIR="$env:LOCALAPPDATA\QingPlayerBuild"
$env:Path="$(Resolve-Path ../../artifacts/qing-player/build/x64);$env:Path"
cargo test --locked --release codec_samples -- --ignored --nocapture
if($LASTEXITCODE){throw "Decode failed; samples retained at $folder"}
Get-ChildItem -LiteralPath $folder.FullName -File | Remove-Item
Remove-Item -LiteralPath $folder.FullName
