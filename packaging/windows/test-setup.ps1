# Tries the Windows setup on this computer, with small stand-ins for ShareX's programs: it updates a published ShareX
# Canary that Inno Setup installed, updates itself while ShareX runs, uninstalls, goes through the windows as a user
# does, and installs for all users. It installs and removes ShareX Canary for real, so it is for a CI computer: it stops
# when ShareX Canary is already installed.
param(
    [Parameter(Mandatory)][ValidateSet("x64", "arm64")][string]$Arch,
    # The setup of a published release that Inno Setup made.
    [Parameter(Mandatory)][string]$PublishedSetup,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$entryName = "Software\Microsoft\Windows\CurrentVersion\Uninstall\496DEB47-1E8B-4F09-ABB9-11018836D983_is1"
$userEntry = "HKCU:\$entryName"
$userDir = Join-Path $env:LOCALAPPDATA "Programs\ShareX Canary"
$allUsersDir = Join-Path $env:ProgramFiles "ShareX Canary"
$silent = @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORUN")
# crates/sharex-updater/src/sys/mod.rs, WINDOWS_INSTALLER_SWITCHES.
$updater = @("/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS")

function Assert([bool]$IsTrue, [string]$What) {
    if (-not $IsTrue) { throw "Failed: $What" }
    Write-Host "ok: $What"
}

function Wait-Until([scriptblock]$Test, [int]$Seconds = 20) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Test)) {
        if ((Get-Date) -gt $deadline) { return $false }
        Start-Sleep -Milliseconds 200
    }
    $true
}

function Get-AllUsersEntry {
    # A 64-bit install, whether the setup itself is 32-bit or 64-bit.
    Get-ItemProperty "HKLM:\$entryName" -ErrorAction SilentlyContinue
}

function Invoke-Program([string]$Path, [string[]]$Arguments, [string]$What) {
    $log = Join-Path $Output (($What -replace "\W+", "-") + ".log")
    $process = Start-Process -FilePath $Path -ArgumentList ($Arguments + "/LOG=`"$log`"") -PassThru
    # Without this, the exit code is not kept.
    $null = $process.Handle
    $ended = $process.WaitForExit(180000)
    if (-not $ended -or $process.ExitCode -ne 0) {
        if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 60 | Write-Host }
        if (-not $ended) { $process.Kill() }
    }
    Assert $ended "$What ends"
    Assert ($process.ExitCode -eq 0) "$What returns 0 (got $($process.ExitCode))"
}

function Uninstall([string]$Directory, [string]$Entry) {
    Get-Process sharex -ErrorAction SilentlyContinue | Stop-Process -Force
    Invoke-Program (Join-Path $Directory "unins000.exe") @("/VERYSILENT", "/SUPPRESSMSGBOXES") "uninstall from $(Split-Path $Directory)"
    # A copy of the uninstaller removes the last files after the first one has ended.
    Assert (Wait-Until { -not (Test-Path -LiteralPath $Directory) }) "no file is left in $Directory"
    Assert (-not (Test-Path $Entry)) "Windows no longer lists ShareX Canary"
    Assert (-not (Test-Path -LiteralPath "HKCU:\Software\Classes\*\shell\ShareX Canary")) "the Explorer menu entry is gone"
}

# The stand-ins: `sharex.exe` has a window and asks Windows to start it again, as an app that the setup can close.
function New-Package([string]$Version, [string]$PackageArch = $Arch) {
    $prebuilt = Join-Path $Output "prebuilt-$Version"
    New-Item -ItemType Directory -Path (Join-Path $prebuilt "Licenses") -Force | Out-Null
    $source = Join-Path $Output "stub.cs"
    Set-Content -LiteralPath $source -Value @"
using System.Runtime.InteropServices;
using System.Windows.Forms;
[assembly: System.Reflection.AssemblyFileVersion("$Version")]
static class Stub {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern int RegisterApplicationRestart(string line, int flags);
    [System.STAThread] static void Main() {
        RegisterApplicationRestart("", 0);
        Application.Run(new Form { Text = "ShareX stand-in", WindowState = FormWindowState.Minimized });
    }
}
"@
    $csc = Get-ChildItem "$env:windir\Microsoft.NET\Framework*\v4*\csc.exe" | Select-Object -First 1
    & $csc.FullName /nologo /target:winexe /reference:System.Windows.Forms.dll "/out:$prebuilt\sharex.exe" $source | Write-Host
    if ($LASTEXITCODE -ne 0) { throw "csc.exe failed" }
    foreach ($name in "sharex-launcher", "sharex-trigger", "sharexcli", "sharex-native-messaging-host") {
        Copy-Item "$prebuilt\sharex.exe" "$prebuilt\$name.exe"
    }
    foreach ($name in "avcodec-63.dll", "avfilter-12.dll", "avformat-63.dll", "avutil-61.dll", "swresample-7.dll", "swscale-10.dll",
        "onnxruntime.dll", "onnxruntime_providers_shared.dll", "DirectML.dll", "Licenses\FFmpeg_license.txt",
        "Licenses\Microsoft.ML.OnnxRuntime.DirectML_license.txt", "Licenses\Microsoft.ML.OnnxRuntime.DirectML_ThirdPartyNotices.txt",
        "Licenses\Microsoft.AI.DirectML_license.txt", "Licenses\Microsoft.AI.DirectML_ThirdPartyNotices.txt",
        "Licenses\libjpeg-turbo_license.txt", "Licenses\ThirdPartyNotices.txt") {
        Set-Content -LiteralPath (Join-Path $prebuilt $name) -Value $name
    }
    & (Join-Path $PSScriptRoot "package-windows.ps1") -Arch $PackageArch -Version $Version -PrebuiltDir $prebuilt -UsePrebuiltNotices -OutputDir $Output | Out-Host
    Join-Path $Output "ShareX-Canary-$Version-windows-$PackageArch-setup.exe"
}

foreach ($path in $userEntry, "HKLM:\$entryName", $userDir, $allUsersDir) {
    if (Test-Path -LiteralPath $path) { throw "ShareX Canary is installed here ($path). This test would replace it." }
}
New-Item -ItemType Directory -Path $Output -Force | Out-Null
$Output = (Resolve-Path $Output).Path
$first = New-Package "90.0.1"
$second = New-Package "90.0.2"
$exe = Join-Path $userDir "sharex.exe"
function Get-Running { Get-Process sharex -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } }

Write-Host "== Update a published ShareX Canary, as its updater does"
Invoke-Program $PublishedSetup ($silent + "/CURRENTUSER") "install the published release"
$published = (Get-ItemProperty $userEntry).DisplayVersion
Invoke-Program $first $updater "update from $published"
Assert ((Get-ItemProperty $userEntry).DisplayVersion -eq "90.0.1") "Windows lists the new version instead of $published"
Assert (-not (Get-AllUsersEntry)) "the update stays in the user's install"
Assert ((Get-Item $exe).VersionInfo.FileVersion -eq "90.0.1") "sharex.exe is the new one"
Assert (Wait-Until { Get-Running }) "ShareX starts after the update"

Write-Host "== Update while ShareX runs"
Assert (Wait-Until { (Get-Running | Select-Object -First 1).MainWindowHandle -ne 0 }) "ShareX has its window"
$before = @(Get-Running).Id
Invoke-Program $second $updater "update a running ShareX"
Assert ((Get-Item $exe).VersionInfo.FileVersion -eq "90.0.2") "sharex.exe was replaced"
Assert (-not (Get-Process -Id $before -ErrorAction SilentlyContinue)) "the old ShareX was closed"
Assert (Wait-Until { Get-Running }) "ShareX runs again"
Uninstall $userDir $userEntry

Write-Host "== Through the windows"
$shown = Start-Process -FilePath $second -ArgumentList "/CURRENTUSER" -PassThru
Start-Sleep -Seconds 8
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$picture.Save((Join-Path $Output "setup.png"))
& taskkill.exe /F /T /PID $shown.Id | Out-Null
$testSetup = Join-Path (Split-Path (& (Join-Path $PSScriptRoot "get-nsh-setup.ps1"))) "Test-Setup.ps1"
& $testSetup $second -Arguments "/CURRENTUSER" -Log (Join-Path $Output "windows.log")
Assert ((Get-Item $exe).VersionInfo.FileVersion -eq "90.0.2") "the windows installed ShareX"
Uninstall $userDir $userEntry

Write-Host "== For all users"
Invoke-Program $second ($silent + "/ALLUSERS") "install for all users"
Assert (Test-Path -LiteralPath (Join-Path $allUsersDir "sharex.exe")) "ShareX is in Program Files"
Assert ((Get-AllUsersEntry).DisplayVersion -eq "90.0.2") "Windows lists it for all users"
Uninstall $allUsersDir "HKLM:\$entryName"

if ($Arch -eq "arm64") {
    Write-Host "== The x64 setup on Windows on Arm"
    $x64 = New-Package "90.0.3" "x64"
    Invoke-Program $x64 ($silent + "/CURRENTUSER") "install the x64 setup"
    Assert (Test-Path -LiteralPath $exe) "ShareX is installed"
    Uninstall $userDir $userEntry
}
