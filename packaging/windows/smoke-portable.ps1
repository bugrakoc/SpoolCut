$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Join-Path $env:RUNNER_TEMP "SpoolCut portable ü $([guid]::NewGuid())"
$oldPath = $env:PATH
$version = (Get-Content -LiteralPath VERSION -Raw).Trim()
$revision = (git rev-parse HEAD).Trim()
try {
    Expand-Archive -LiteralPath "dist-windows/SpoolCut-${version}-Windows-x86_64.zip" -DestinationPath $root
    $bundle = Join-Path $root 'SpoolCut'
    $bin = Join-Path $bundle 'bin'
    if ((Get-Content -LiteralPath (Join-Path $bundle 'source-revision.txt') -Raw).Trim() -ne $revision) {
        throw "Package source revision differs from the build"
    }
    foreach ($file in @('MSYS2-packages.tsv', 'FFmpeg-buildconf.txt', 'LICENSE')) {
        if ((Get-Item -LiteralPath (Join-Path $bundle $file)).Length -eq 0) { throw "Empty package metadata $file" }
    }
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:SPOOLCUT_QT_TEST_AUDIO_NULL = '1'
    Remove-Item Env:SPOOLCUT_QT_PREVIEW -ErrorAction SilentlyContinue
    $cli = Join-Path $bin 'spoolcut-cli.exe'
    $ffmpeg = Join-Path $bin 'ffmpeg.exe'
    $desktop = Join-Path $bin 'SpoolCut.exe'
    if ((& $cli --version) -ne "SpoolCut $version") { throw "Wrong bundled CLI version" }
    if ((Get-Item -LiteralPath $desktop).VersionInfo.ProductVersion -ne $version) {
        throw "Wrong desktop executable version"
    }
    if ((Get-Item -LiteralPath $cli).VersionInfo.ProductVersion -ne $version) {
        throw "Wrong CLI executable metadata version"
    }
    $avc = Join-Path $root 'test ç AVC.mp4'
    $hevc = Join-Path $root 'test ü HEVC Main 10.mp4'
    & $ffmpeg -nostdin -v error -f lavfi -i 'testsrc2=size=320x180:rate=25:duration=2' -f lavfi -i 'sine=sample_rate=48000:duration=2' -c:v libx264 -c:a aac $avc
    & $ffmpeg -nostdin -v error -f lavfi -i 'testsrc2=size=3840x2160:rate=25:duration=1' -f lavfi -i 'sine=sample_rate=48000:duration=1' -c:v libx265 -preset ultrafast -x265-params 'pools=2:frame-threads=2:log-level=error:open-gop=0' -pix_fmt yuv420p10le -tag:v hvc1 -c:a aac $hevc
    foreach ($video in @($avc, $hevc)) {
        $other = "${video}.mkv"
        & $ffmpeg -nostdin -v error -i $video -map 0 -c copy $other
        $project = "${video}.spoolcut.json"
        $sources = @{ A = Split-Path -Leaf $video; B = Split-Path -Leaf $other }
        $clips = foreach ($id in @('A', 'B')) {
            $info = ((& $cli inspect (Join-Path $root $sources[$id])) -join [Environment]::NewLine) | ConvertFrom-Json
            @{ source = $id; in_pts = $info.safe_in_pts[0]; out_pts = $info.video_end_pts }
        }
        @{ sources = $sources; clips = @($clips) } |
            ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $project -Encoding utf8NoBOM
        & $cli plan $project
        foreach ($extension in @('mkv', 'mp4', 'mov')) {
            $output = "${video}.joined.$extension"
            & $cli export $project $output
            & $ffmpeg -nostdin -v error -xerror -i $output -f null -
            Write-Host "Exported and decoded $output with the relocated CLI and tools"
        }
        $process = Start-Process -FilePath $desktop -ArgumentList @('--smoke', ('"' + $video + '"'), ('"' + $other + '"')) -WorkingDirectory $root -PassThru
        try {
            if (!$process.WaitForExit(22000)) { throw "SpoolCut hung opening $video" }
            if ($process.ExitCode -ne 0) { throw "SpoolCut exited with $($process.ExitCode) opening $video" }
            Write-Host "Opened $video with the packaged Windows default renderer"
        } finally {
            if (!$process.HasExited) { $process.Kill() }
            $process.Dispose()
        }
    }
    $silent = Join-Path $root 'video-only.mov'
    $speedProject = Join-Path $root 'speed.spoolcut.json'
    $speedOutput = Join-Path $root 'half-speed.mp4'
    & $ffmpeg -nostdin -v error -f lavfi -i 'testsrc2=size=320x180:rate=50:duration=2' -c:v libx264 -an $silent
    $info = ((& $cli inspect $silent) -join [Environment]::NewLine) | ConvertFrom-Json
    if ($info.audio_codec -or $info.nominal_frame_rate.numerator -ne 50 -or $info.nominal_frame_rate.denominator -ne 1) {
        throw "Expected a video-only 50 fps speed fixture"
    }
    @{
        sources = @{ silent = Split-Path -Leaf $silent }
        timeline_fps = @{ mode = 'manual'; rate = '25/1' }
        clips = @(@{ source = 'silent'; in_pts = $info.safe_in_pts[0]; out_pts = $info.video_end_pts })
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $speedProject -Encoding utf8NoBOM
    & $cli export $speedProject $speedOutput
    & $ffmpeg -nostdin -v error -xerror -i $speedOutput -f null -
    $ffprobe = Join-Path $bin 'ffprobe.exe'
    $seconds = & $ffprobe -v error -show_entries format=duration -of 'default=nw=1:nk=1' $speedOutput
    if ($seconds -ne '4.000000') { throw "Expected four seconds from half-speed export, got $seconds" }
} finally {
    $env:PATH = $oldPath
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
