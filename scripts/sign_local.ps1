param(
    [string]$Subject = "CN=xgoat-tbh ValTrack Dev"
)

$ErrorActionPreference = "Stop"
$signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName

if (-not $signtool) {
    throw "Windows SDK signtool.exe not found."
}

$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $Subject } |
    Select-Object -First 1

if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $Subject -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddYears(3)
    $cerOut = Join-Path $PSScriptRoot "valtrack-local-dev.cer"
    Export-Certificate -Cert $cert -FilePath $cerOut | Out-Null
    Write-Host "Created self-signed local cert: $cerOut (import into Trusted Root on this PC to remove local untrusted prompt)."
}

foreach ($bin in @("target\release\valtrack.exe", "target\release\valtrack-setup.exe")) {
    if (Test-Path $bin) {
        & $signtool sign /fd SHA256 /sha1 $cert.Thumbprint /tr http://timestamp.digicert.com /td SHA256 $bin
    }
}
