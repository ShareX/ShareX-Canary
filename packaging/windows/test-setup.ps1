# Tries the Windows setup on this computer, with small stand-ins for ShareX's programs: it updates a published ShareX
# Canary that Inno Setup installed for all users, updates itself while ShareX runs, uninstalls, and does the same for one
# user after going through the windows as that user does. It installs and removes ShareX Canary for real, so it is for a CI computer: it stops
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
$allUsersEntry = "HKLM:\$entryName"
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

foreach ($path in $userEntry, $allUsersEntry, $userDir, $allUsersDir) {
    if (Test-Path -LiteralPath $path) { throw "ShareX Canary is installed here ($path). This test would replace it." }
}
New-Item -ItemType Directory -Path $Output -Force | Out-Null
$Output = (Resolve-Path $Output).Path
$first = New-Package "90.0.1"
$second = New-Package "90.0.2"
function Get-Running([string]$Directory) {
    Get-Process sharex -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $Directory "sharex.exe") }
}

# What the updater does: the setup finds the install that is there, closes ShareX and starts it again.
function Update([string]$Setup, [string]$Version, [string]$Directory, [string]$Entry, [string]$What) {
    $before = @(Get-Running $Directory).Id
    Invoke-Program $Setup $updater $What
    Assert ((Get-ItemProperty $Entry).DisplayVersion -eq $Version) "Windows lists $Version"
    Assert (@($userEntry, $allUsersEntry | Where-Object { Test-Path $_ }).Count -eq 1) "there is one install"
    Assert ((Get-Item "$Directory\sharex.exe").VersionInfo.FileVersion -eq $Version) "sharex.exe is $Version"
    if ($before) { Assert (-not (Get-Process -Id $before -ErrorAction SilentlyContinue)) "the old ShareX was closed" }
    Assert (Wait-Until { Get-Running $Directory }) "ShareX runs after it"
    Assert (Wait-Until { (Get-Running $Directory | Select-Object -First 1).MainWindowHandle -ne 0 }) "ShareX has its window"
}

Write-Host "== Update the published ShareX Canary, which is installed for all users"
Invoke-Program $PublishedSetup $silent "install the published release"
Write-Host "published: $((Get-ItemProperty $allUsersEntry).DisplayVersion)"
Update $first "90.0.1" $allUsersDir $allUsersEntry "update the published release"
Update $second "90.0.2" $allUsersDir $allUsersEntry "update a running ShareX"
Uninstall $allUsersDir $allUsersEntry

Write-Host "== Through the windows, for one user"
$shown = Start-Process -FilePath $first -ArgumentList "/CURRENTUSER" -PassThru
Start-Sleep -Seconds 8
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$picture.Save((Join-Path $Output "setup.png"))
& taskkill.exe /F /T /PID $shown.Id | Out-Null
$testSetup = Join-Path (Split-Path (& (Join-Path $PSScriptRoot "get-nsh-setup.ps1"))) "Test-Setup.ps1"
& $testSetup $first -Arguments "/CURRENTUSER" -Log (Join-Path $Output "windows.log")
Assert (Test-Path -LiteralPath "$userDir\sharex.exe") "ShareX is in the user's folder"
Update $second "90.0.2" $userDir $userEntry "update the user's ShareX"
Uninstall $userDir $userEntry

if ($Arch -eq "arm64") {
    Write-Host "== The x64 setup on Windows on Arm"
    $x64 = New-Package "90.0.3" "x64"
    Invoke-Program $x64 ($silent + "/CURRENTUSER") "install the x64 setup"
    Assert (Test-Path -LiteralPath "$userDir\sharex.exe") "ShareX is installed"
    Uninstall $userDir $userEntry
}
