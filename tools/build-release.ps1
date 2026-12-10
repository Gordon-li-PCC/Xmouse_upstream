param(
    [string]$OutDir = "",
    [string]$ViGEmClientDll = "",
    [string]$CertificateThumbprint = "",
    [string]$TimestampServer = "http://timestamp.digicert.com"
)
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $project
try {
    & cargo build --locked --release --bin xstreampad
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed.' }
    $metadataText = & cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed.' }
    $metadata = $metadataText | ConvertFrom-Json
    $package = $metadata.packages | Where-Object name -EQ 'xstreampad'
    if ([string]::IsNullOrWhiteSpace($OutDir)) {
        $OutDir = Join-Path $project "dist\XStreamPad-$($package.version)-windows-x64"
    }
    $OutDir = [IO.Path]::GetFullPath($OutDir)
    if (Test-Path -LiteralPath $OutDir) { throw "Output already exists; choose a new directory: $OutDir" }
    $exe = Join-Path $metadata.target_directory 'release\xstreampad.exe'
    if (-not (Test-Path -LiteralPath $exe)) { throw "Executable not found: $exe" }
    $notices = Join-Path $project 'licenses\dependencies.json'
    if (-not (Test-Path -LiteralPath $notices)) { throw 'Generate dependency notices with tools/collect-licenses.py first.' }
    $noticeData = Get-Content -LiteralPath $notices -Raw | ConvertFrom-Json
    $lockHash = (Get-FileHash -LiteralPath (Join-Path $project 'Cargo.lock') -Algorithm SHA256).Hash
    if ($noticeData.cargoLockSha256 -ne $lockHash) { throw 'Cargo.lock changed; regenerate dependency notices first.' }
    if ($ViGEmClientDll) {
        $ViGEmClientDll = (Resolve-Path -LiteralPath $ViGEmClientDll).Path
        if ([IO.Path]::GetFileName($ViGEmClientDll) -ne 'ViGEmClient.dll') { throw 'Expected ViGEmClient.dll.' }
    }
    New-Item -ItemType Directory -Path $OutDir | Out-Null
    $outputExe = Join-Path $OutDir 'XStreamPad.exe'
    Copy-Item -LiteralPath $exe -Destination $outputExe
    foreach ($file in @('mouse_layout.json', 'LICENSE', 'NOTICE.md', 'THIRD_PARTY_NOTICES.md')) {
        Copy-Item -LiteralPath (Join-Path $project $file) -Destination $OutDir
    }
    Copy-Item -LiteralPath (Join-Path $project 'docs\USER_GUIDE.zh-CN.md') -Destination (Join-Path $OutDir '使用说明.md')
    Copy-Item -LiteralPath (Join-Path $project 'docs\VEYRA_AND_CAPTURE.zh-CN.md') -Destination (Join-Path $OutDir 'Veyra与采集卡说明.md')
    Copy-Item -LiteralPath (Join-Path $project 'docs\SIGNING.zh-CN.md') -Destination (Join-Path $OutDir '签名说明.md')
    Copy-Item -LiteralPath (Join-Path $project 'docs\ViGEmClient-LICENSE.txt') -Destination $OutDir
    Copy-Item -LiteralPath (Join-Path $project 'licenses') -Destination $OutDir -Recurse
    New-Item -ItemType Directory -Path (Join-Path $OutDir 'licenses\fonts') -Force | Out-Null
    foreach ($fontLicense in @('OFL.txt', 'NotoSansSC-OFL.txt')) {
        Copy-Item -LiteralPath (Join-Path $project "assets\fonts\$fontLicense") -Destination (Join-Path $OutDir 'licenses\fonts')
    }
    Set-Content -LiteralPath (Join-Path $OutDir 'portable.flag') -Value 'Keep configuration beside this executable.' -Encoding ascii
    Set-Content -LiteralPath (Join-Path $OutDir '启动.bat') -Value "@echo off`r`ncd /d `"%~dp0`"`r`nstart `"`" `"XStreamPad.exe`"" -Encoding ascii
    if ($ViGEmClientDll) { Copy-Item -LiteralPath $ViGEmClientDll -Destination $OutDir }
    if ($CertificateThumbprint) {
        & (Join-Path $PSScriptRoot 'sign-release.ps1') -File $outputExe -CertificateThumbprint $CertificateThumbprint -TimestampServer $TimestampServer
    }
    $hash = (Get-FileHash -LiteralPath $outputExe -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -LiteralPath (Join-Path $OutDir 'SHA256SUMS.txt') -Value "$hash  XStreamPad.exe" -Encoding ascii
    Write-Output "Release ready: $OutDir"
} finally { Pop-Location }
