param([string]$Publisher = 'Gordon-li-PCC')
$ErrorActionPreference = 'Stop'
if ($Publisher -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$') {
    throw 'Use a simple publisher name without certificate subject delimiters.'
}
$subject = "CN=$Publisher"
$friendlyName = "XStreamPad self-signed code signing ($Publisher)"
$certificate = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $subject -and $_.FriendlyName -eq $friendlyName -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date).AddDays(30) } |
    Sort-Object NotAfter -Descending | Select-Object -First 1
if (-not $certificate) {
    $certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject `
        -FriendlyName $friendlyName -KeyAlgorithm RSA -KeyLength 3072 -HashAlgorithm SHA256 `
        -KeyExportPolicy NonExportable -CertStoreLocation 'Cert:\CurrentUser\My' `
        -NotAfter (Get-Date).AddYears(2)
}
# The private key stays in the user's certificate store. No trusted root/publisher
# stores are changed. This certificate does not establish public publisher trust.
$certificate | Select-Object Subject, Thumbprint, NotAfter, HasPrivateKey
