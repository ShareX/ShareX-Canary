# Downloads the pinned NSH Setup (https://github.com/huacnlee/nsh-setup), which compiles ShareX-setup.iss, and writes the
# path of its ISCC.exe to the output. The archive is checked against its hash before anything of it runs. To move to
# another version, change both values; the Windows installer workflow then tries the setup on real Windows.
param(
    [string]$Directory = (Join-Path ([System.IO.Path]::GetTempPath()) "sharex-nsh-setup")
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$version = "0.1.2"
$sha256 = "d1a3927b307cf85121dd42e883489afc6df56aaabc709069f11e05694c745b4d"

New-Item -ItemType Directory -Path $Directory -Force | Out-Null
$zip = Join-Path $Directory "nsh-setup-$version.zip"
if (-not (Test-Path -LiteralPath $zip) -or (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) {
    Invoke-WebRequest "https://github.com/huacnlee/nsh-setup/releases/download/v$version/nsh-setup-windows-x86_64.zip" -OutFile $zip
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    if ($hash -ne $sha256) {
        Remove-Item -LiteralPath $zip -Force
        throw "NSH Setup $version has SHA-256 $hash, expected $sha256"
    }
}
# Unpacked each time, so that what runs is what was checked.
$unpacked = Join-Path $Directory $version
if (Test-Path -LiteralPath $unpacked) {
    Remove-Item -LiteralPath $unpacked -Recurse -Force
}
Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
Join-Path $unpacked "nsh-setup\ISCC.exe"
