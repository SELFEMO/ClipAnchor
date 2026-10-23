# Downloads a named ClipAnchor package from the highest pre-release-v / release-v tag and installs it silently.
# The file name stays stable. The version after v is what decides which release is newest.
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
if ($Package -match '[\\/]' -or $Package.Contains('..')) {
    throw 'Package must be a file name from the GitHub release.'
}

function Get-NewestClipAnchorRelease {
    param($Releases)

    $best = $null
    $bestNumbers = $null
    foreach ($release in @($Releases)) {
        if ($release.draft) { continue }
        $tag = [string]$release.tag_name
        if ($tag -notmatch '^(?:pre-release|release)-v(.+)$') { continue }
        $numbers = @([regex]::Matches($Matches[1], '\d+') | ForEach-Object { [int]$_.Value })
        if ($numbers.Count -eq 0) { continue }
        if ($null -eq $best) {
            $best = $release
            $bestNumbers = $numbers
            continue
        }
        $count = [Math]::Max($numbers.Count, $bestNumbers.Count)
        $isNewer = $false
        for ($index = 0; $index -lt $count; $index++) {
            $left = if ($index -lt $numbers.Count) { $numbers[$index] } else { 0 }
            $right = if ($index -lt $bestNumbers.Count) { $bestNumbers[$index] } else { 0 }
            if ($left -gt $right) { $isNewer = $true; break }
            if ($left -lt $right) { break }
        }
        if ($isNewer) {
            $best = $release
            $bestNumbers = $numbers
        }
    }
    return $best
}

function Assert-ReleaseAssetUrl {
    param([string]$Value)
    $uri = [Uri]$Value
    if ($uri.Scheme -ne 'https' -or $uri.Host -ne 'github.com' -or $uri.UserInfo -or -not $uri.IsDefaultPort -or -not $uri.AbsolutePath.StartsWith('/SELFEMO/ClipAnchor/releases/download/')) {
        throw 'Installer asset must belong to the ClipAnchor release repository.'
    }
}

if ([System.IO.Path]::GetExtension($Package) -ne '.exe') {
    throw 'This installer command accepts only the NSIS EXE package.'
}
$releases = Invoke-RestMethod -Uri 'https://api.github.com/repos/SELFEMO/ClipAnchor/releases' -Headers @{
    Accept = 'application/vnd.github+json'
    'User-Agent' = 'ClipAnchor-Install'
}
$release = Get-NewestClipAnchorRelease $releases
if ($null -eq $release) { throw 'No compatible ClipAnchor release is available.' }
$assets = @($release.assets | Where-Object { $_.name -eq $Package })
$manifests = @($release.assets | Where-Object { $_.name -eq 'SHA256SUMS' })
if ($assets.Count -ne 1 -or $manifests.Count -ne 1) {
    throw 'The release must include the requested installer and its SHA256SUMS manifest.'
}
Assert-ReleaseAssetUrl $assets[0].browser_download_url
Assert-ReleaseAssetUrl $manifests[0].browser_download_url
$manifest = (Invoke-WebRequest -Uri $manifests[0].browser_download_url -UseBasicParsing).Content
if ($manifest -is [byte[]]) { $manifest = [Text.Encoding]::UTF8.GetString($manifest) }
$hashes = @([string]$manifest -split "`r?`n" | ForEach-Object {
    if ($_ -match '^([a-fA-F0-9]{64})\s+\*?(.+)$' -and $Matches[2] -ceq $Package) { $Matches[1].ToLowerInvariant() }
})
if ($hashes.Count -ne 1) { throw 'Release checksum is missing or ambiguous.' }

# 唯一临时目录隔离并行安装，下载摘要必须匹配发布清单后才允许执行。
# A unique temporary directory isolates concurrent installs; execution requires a matching published digest.
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ('ClipAnchor-install-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null
$downloadPath = Join-Path $staging $Package
try {
    Invoke-WebRequest -Uri $assets[0].browser_download_url -OutFile $downloadPath -UseBasicParsing
    if ((Get-FileHash -LiteralPath $downloadPath -Algorithm SHA256).Hash -ine $hashes[0]) { throw 'Downloaded installer checksum does not match the release manifest.' }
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
