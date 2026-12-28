# Only the hosted qualification job uses this disposable 128 MiB disk.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'This check requires a GitHub-hosted Windows runner'
}
$image = Join-Path $env:RUNNER_TEMP "$(New-Guid).vhdx"
$script = "$image.txt"
$label = "SC$((New-Guid).ToString('N').Substring(0, 12))"
@"
create vdisk file="$image" maximum=128 type=expandable
select vdisk file="$image"
attach vdisk
create partition primary
format fs=ntfs label=$label quick
assign
"@ | Set-Content -Path $script -Encoding ascii
try {
    diskpart /s $script
    if ($LASTEXITCODE) { throw "Failed to create test volume" }
    $volume = Get-DiskImage -ImagePath $image | Get-Disk | Get-Partition | Get-Volume |
        Where-Object { $_.FileSystemLabel -eq $label }
    if (!$volume.DriveLetter -or $volume.Size -gt 128MB) { throw "Unexpected test volume" }
    python tests/windows_volume.py "candidate/SpoolCut/bin" "$($volume.DriveLetter):\"
    if ($LASTEXITCODE) { throw "Mid-write space check failed" }
} finally {
    if (Test-Path $image) {
        Dismount-DiskImage -ImagePath $image
        Remove-Item -LiteralPath $image
    }
    Remove-Item -LiteralPath $script
}
