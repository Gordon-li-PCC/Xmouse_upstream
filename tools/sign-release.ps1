param(
    [Parameter(Mandatory)] [string]$File,
    [Parameter(Mandatory)] [string]$CertificateThumbprint,
    [string]$TimestampServer = 'http://timestamp.digicert.com',
    [string]$SignTool = 'signtool.exe'
)
$ErrorActionPreference = 'Stop'
$resolvedFile = (Resolve-Path -LiteralPath $File).Path
$thumbprint = $CertificateThumbprint -replace '\s', ''
if ($thumbprint -notmatch '^[0-9a-fA-F]{40}$') { throw 'Provide the 40-character certificate thumbprint.' }
# Uses a certificate already in CurrentUser\My. No private keys or passwords in this repository.
& $SignTool sign /sha1 $thumbprint /fd SHA256 /tr $TimestampServer /td SHA256 $resolvedFile
if ($LASTEXITCODE -ne 0) { throw 'Authenticode signing failed.' }
$signature = Get-AuthenticodeSignature -LiteralPath $resolvedFile
Write-Output ($signature | Select-Object Path, Status, StatusMessage)
if (-not $signature.SignerCertificate) { throw 'The resulting executable has no Authenticode signer.' }
# Self-signed test certificates may produce NotTrusted until explicitly trusted on the test PC.
if ($signature.Status -ne 'Valid') { Write-Warning 'Signature exists but Windows does not currently trust it. See docs/SIGNING.zh-CN.md.' }
