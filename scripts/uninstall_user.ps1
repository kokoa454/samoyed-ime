param(
    [string]$TsfModulePath
)

$ErrorActionPreference = "Stop"

function Write-SamoyedProgress {
    param(
        [int]$Percent,
        [string]$Phase
    )

    if ($env:SAMOYED_GUI_PROGRESS -ne "1") {
        return
    }

    $bytes = [Text.Encoding]::ASCII.GetBytes("SAMOYED_PROGRESS|$Percent|$Phase`n")
    $stream = [Console]::OpenStandardOutput()
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Flush()
}

$clsid = "{cedc333b-8783-4e6e-9bf5-45310d7bffae}"
$profileGuid = "{d75a0971-4669-49ea-8ffe-42dc31386891}"
$langId = 0x0411

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $powerShellPath = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "{0}"' -f $PSCommandPath
    if ($TsfModulePath) {
        $arguments += ' -TsfModulePath "{0}"' -f $TsfModulePath
    }
    try {
        $process = Start-Process -FilePath $powerShellPath -ArgumentList $arguments -Verb RunAs -Wait -PassThru
        exit $process.ExitCode
    }
    catch {
        throw "Administrator approval is required to uninstall Samoyed IME. $($_.Exception.Message)"
    }
}

if (-not [Environment]::Is64BitProcess) {
    throw "Run this uninstaller from 64-bit PowerShell."
}
if (-not $env:ProgramFiles) {
    throw "ProgramFiles is not available."
}

Write-SamoyedProgress 5 CHECKING

$installRoot = Join-Path $env:ProgramFiles "SamoyedIME"
$installRoot = [IO.Path]::GetFullPath($installRoot)
$installMarker = Join-Path $installRoot ".samoyed-ime-install.json"
$installedDll = Join-Path $installRoot "ime_tsf.dll"
$installedModule = Join-Path $installRoot "user_tsf.psm1"
$clsidRegistryPath = "Software\Classes\CLSID\$clsid"
$inprocRegistryPath = "$clsidRegistryPath\InprocServer32"
$uninstallRegistryPath = "Software\Microsoft\Windows\CurrentVersion\Uninstall\SamoyedIME"

if (-not (Test-Path -LiteralPath $installMarker -PathType Leaf)) {
    throw "Samoyed IME is not installed on this computer."
}

$marker = Get-Content -LiteralPath $installMarker -Raw | ConvertFrom-Json
if ($marker.Product -ne "Samoyed IME" -or
    $marker.Clsid -ne $clsid -or
    $marker.Profile -ne $profileGuid -or
    -not [string]::Equals(
        [IO.Path]::GetFullPath($marker.InstallPath),
        $installRoot,
        [StringComparison]::OrdinalIgnoreCase
    )) {
    throw "The installation marker does not match this computer installation. No files were removed."
}

$inprocKey = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($inprocRegistryPath)
if (-not $inprocKey) {
    throw "The machine-wide COM registration is missing. No installation files were removed."
}
try {
    $registeredDll = $inprocKey.GetValue("")
}
finally {
    $inprocKey.Dispose()
}

if (-not $registeredDll -or
    -not [string]::Equals(
        [IO.Path]::GetFullPath($registeredDll),
        [IO.Path]::GetFullPath($installedDll),
        [StringComparison]::OrdinalIgnoreCase
    )) {
    throw "The machine-wide COM registration points outside this installation. No files were removed."
}

if (Test-Path -LiteralPath $installedDll -PathType Leaf) {
    try {
        $file = [IO.File]::Open(
            $installedDll,
            [IO.FileMode]::Open,
            [IO.FileAccess]::ReadWrite,
            [IO.FileShare]::None
        )
        $file.Dispose()
    }
    catch {
        throw "The IME DLL cannot be opened exclusively. Switch to another IME, close applications using it, and run uninstall again. $($_.Exception.Message)"
    }
}

Write-SamoyedProgress 45 REMOVING_PROFILE

if ($TsfModulePath) {
    $moduleToImport = (Resolve-Path -LiteralPath $TsfModulePath -ErrorAction Stop).Path
}
else {
    $moduleToImport = $installedModule
}

if (-not (Test-Path -LiteralPath $moduleToImport -PathType Leaf)) {
    throw "The TSF unregistration helper is missing. No registration or files were removed."
}

Import-Module $moduleToImport -Force
[SamoyedUserTsf]::Unregister($clsid, $profileGuid, [uint16]$langId)
Remove-Module user_tsf -Force

Remove-Item -LiteralPath "HKLM:\$clsidRegistryPath" -Recurse -Force
if (Test-Path -LiteralPath "HKLM:\$uninstallRegistryPath") {
    Remove-Item -LiteralPath "HKLM:\$uninstallRegistryPath" -Recurse -Force
}

Write-SamoyedProgress 80 REMOVING_FILES

foreach ($ownedFile in @(
    (Join-Path $installRoot "ime_tsf.dll"),
    (Join-Path $installRoot "samoyed-ime-settings.exe"),
    (Join-Path $installRoot "samoyed-ime.ico"),
    (Join-Path $installRoot "samoyed-ime.png"),
    (Join-Path $installRoot "user_tsf.psm1"),
    (Join-Path $installRoot "uninstall_user.ps1"),
    (Join-Path $installRoot ".samoyed-ime-install.json")
)) {
    if (Test-Path -LiteralPath $ownedFile -PathType Leaf) {
        Remove-Item -LiteralPath $ownedFile -Force
    }
}

if (Test-Path -LiteralPath $installRoot -PathType Container) {
    $remainingFiles = Get-ChildItem -LiteralPath $installRoot -Force
    if ($remainingFiles) {
        throw "TSF registration was removed, but unexpected files remain in '$installRoot'. They were not deleted."
    }
    Remove-Item -LiteralPath $installRoot -Force
}

Write-Host "Samoyed IME was uninstalled from this computer."
