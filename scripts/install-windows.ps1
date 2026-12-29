param(
    [Parameter(Mandatory = $true)]
    [string]$Destination,
    [string]$Package
)

$ErrorActionPreference = 'Stop'

$Destination = $Destination.Trim(' ').Replace('/', '\')
if ($Destination -notmatch '^(?:[a-z]:\\|\\\\[^\\]+\\[^\\]+)' -or
    $Destination -match '["\r\n\0]|(?:^|\\)\.\.(?:\\|$)') {
    throw 'Destination must be an absolute Windows path without quotes, line breaks, NUL or parent segments.'
}
$Destination = [System.IO.Path]::GetFullPath($Destination)
if ($Destination -ne [System.IO.Path]::GetPathRoot($Destination)) {
    $Destination = $Destination.TrimEnd('\')
}
# 通过 IsWow64Process2 读取宿主原生架构，避免在 32 位 PowerShell 下误装错误架构安装包。
# Query native OS architecture via IsWow64Process2 so 32-bit PowerShell never installs the wrong arch.
if (-not ('ClipAnchor.NativeSystem' -as [type])) {
    Add-Type -Namespace ClipAnchor -Name NativeSystem -MemberDefinition @'
[DllImport("kernel32.dll")]
public static extern IntPtr GetCurrentProcess();
[DllImport("kernel32.dll")]
public static extern bool IsWow64Process2(IntPtr process, out ushort processMachine, out ushort nativeMachine);
'@
}
[uint16]$processMachine = 0
[uint16]$nativeMachine = 0
if (-not [ClipAnchor.NativeSystem]::IsWow64Process2([ClipAnchor.NativeSystem]::GetCurrentProcess(), [ref]$processMachine, [ref]$nativeMachine)) {
    throw 'IsWow64Process2 failed to identify the native Windows architecture.'
}
$expectedPackage = switch ($nativeMachine) {
    0x014C { 'ClipAnchor_Windows_x86.exe' }
    0x8664 { 'ClipAnchor_Windows_x64.exe' }
    0xAA64 { 'ClipAnchor_Windows_arm64.exe' }
    default { throw "Unsupported native Windows machine: $nativeMachine." }
}
if ($PSBoundParameters.ContainsKey('Package') -and -not [string]::Equals($Package, $expectedPackage, [StringComparison]::Ordinal)) {
    throw "Expected $expectedPackage for this Windows architecture."
}
$Package = $expectedPackage

# 选取最新正式版并强制核对 GitHub 提供的 SHA-256 摘要，校验通过后再以静默模式运行安装程序。
# Pick the newest stable release, enforce the GitHub SHA-256 digest, and run the installer silently.
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$releases = Invoke-RestMethod -Uri 'https://api.github.com/repos/SELFEMO/ClipAnchor/releases?per_page=100' -Headers @{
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
