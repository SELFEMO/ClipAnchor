param(
    [Parameter(Mandatory = $true)]
    [string]$Destination,
    [string]$Package = 'ClipAnchor_Windows_x64.exe'
)

$ErrorActionPreference = 'Stop'

$Destination = $Destination.Trim().TrimEnd('\')
if ([string]::IsNullOrWhiteSpace($Destination)) {
    throw 'Destination is required.'
}
$cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($cpu -ne 'AMD64' -or $Package -cne 'ClipAnchor_Windows_x64.exe') {
    throw "Only ClipAnchor_Windows_x64.exe on Windows x64 is supported. Requested $Package on $cpu."
}

$releases = Invoke-RestMethod -Uri 'https://api.github.com/repos/SELFEMO/ClipAnchor/releases' -Headers @{
    Accept = 'application/vnd.github+json'
    'User-Agent' = 'ClipAnchor-Install'
}
$release = $null
$bestVersion = $null
foreach ($candidate in $releases) {
    if ($candidate.draft -or $candidate.prerelease) { continue }
    if ($candidate.tag_name -cmatch '^release-v((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))\z') {
        $version = [version]$Matches[1]
        if ($null -eq $bestVersion -or $version -gt $bestVersion) {
            $release = $candidate
            $bestVersion = $version
        }
    }
}
if ($null -eq $release) { throw 'No stable ClipAnchor release is available.' }
$assets = @($release.assets | Where-Object { $_.name -ceq $Package })
if ($assets.Count -ne 1) { throw "Expected one $Package in $($release.tag_name), found $($assets.Count)." }
$asset = $assets[0]
if ($asset.state -cne 'uploaded') { throw "$Package has not finished uploading." }
if ($asset.browser_download_url -cne "https://github.com/SELFEMO/ClipAnchor/releases/download/$($release.tag_name)/$Package") {
    throw "Unexpected download URL for $Package in $($release.tag_name)."
}
if ([string]$asset.digest -cnotmatch '^sha256:([0-9a-fA-F]{64})\z') {
    throw "Missing or invalid GitHub SHA-256 digest for $Package in $($release.tag_name)."
}
$expectedHash = $Matches[1]

$staging = Join-Path ([System.IO.Path]::GetTempPath()) ('ClipAnchor-install-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null
$downloadPath = Join-Path $staging $Package
try {
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $downloadPath -UseBasicParsing
    if ((Get-FileHash -LiteralPath $downloadPath -Algorithm SHA256).Hash -ine $expectedHash) { throw "Downloaded $Package does not match its GitHub SHA-256 digest." }
    $startInfo = New-Object System.Diagnostics.ProcessStartInfo
    $startInfo.FileName = $downloadPath
    $startInfo.UseShellExecute = $true
    $startInfo.Arguments = "/S /NS /D=$Destination"
    $process = [System.Diagnostics.Process]::Start($startInfo)
    if ($null -eq $process) { throw 'The installer did not start.' }
    $process.WaitForExit()
    if (@(0, 3010, 1641) -notcontains [int]$process.ExitCode) { throw "The installer failed with exit code $($process.ExitCode)." }
    Write-Host "ClipAnchor installed to $Destination"
} finally {
    # 只删除本次创建的完整路径，保留其它终端正在使用的下载文件。
    # Remove only this attempt's exact paths, preserving downloads used by other terminals.
    if (Test-Path -LiteralPath $downloadPath) { Remove-Item -LiteralPath $downloadPath -Force }
    if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Force }
}
