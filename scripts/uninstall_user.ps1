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

if (-not ([System.Management.Automation.PSTypeName]'SamoyedPendingDelete').Type) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class SamoyedPendingDelete {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool MoveFileEx(string lpExistingFileName, string lpNewFileName, uint dwFlags);
}
"@
}

function Add-PendingDelete {
    param(
        [string]$Path
    )

    if ([SamoyedPendingDelete]::MoveFileEx($Path, $null, 0x4)) {
        return $true
    }

    try {
        $sessionManagerPath = "HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager"
        $existing = (Get-ItemProperty -LiteralPath $sessionManagerPath -Name PendingFileRenameOperations -ErrorAction SilentlyContinue).PendingFileRenameOperations
        if ($null -eq $existing) {
            $existing = @()
        }
        if (@($existing) -contains $Path) {
            return $true
        }
        $updated = @($existing) + @($Path, "")
        Set-ItemProperty -LiteralPath $sessionManagerPath -Name PendingFileRenameOperations -Value $updated -Type MultiString -ErrorAction Stop
        return $true
    }
    catch {
        return $false
    }
}

function Remove-OrScheduleFile {
    param(
        [string]$Path
    )

    try {
        Remove-Item -LiteralPath $Path -Force -ErrorAction Stop
        return ""
    }
    catch {
        # Schedule deletion of in-use files on the next restart.
        if (Add-PendingDelete $Path) {
            return $Path
        }

        $pendingPath = "$Path.pending-delete"
        Move-Item -LiteralPath $Path -Destination $pendingPath -Force -ErrorAction Stop
        $null = Add-PendingDelete $pendingPath

        return $pendingPath
    }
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
$tipRegistryPath = "Software\Microsoft\CTF\TIP\$clsid"
$uninstallRegistryPath = "Software\Microsoft\Windows\CurrentVersion\Uninstall\SamoyedIME"

$hasMarker = Test-Path -LiteralPath $installMarker -PathType Leaf
$hasInstallRoot = Test-Path -LiteralPath $installRoot -PathType Container
$hasClsidKey = $null -ne [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($inprocRegistryPath)
if (-not $hasMarker -and -not $hasInstallRoot -and -not $hasClsidKey) {
    throw "Samoyed IME is not installed on this computer."
}

if ($hasMarker) {
    $marker = Get-Content -LiteralPath $installMarker -Raw | ConvertFrom-Json
    if ($marker.Product -ne "Samoyed IME" -or
        $marker.Clsid -ne $clsid -or
        $marker.Profile -ne $profileGuid -or
        -not [string]::Equals(
            [IO.Path]::GetFullPath($marker.InstallPath),
            $installRoot,
            [StringComparison]::OrdinalIgnoreCase
        )) {
        throw "The installation marker does not match this computer installation. No registration or files were removed."
    }
}

$registeredDll = $null
$inprocKey = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($inprocRegistryPath)
if ($inprocKey) {
    try {
        $registeredDll = $inprocKey.GetValue("")
    }
    finally {
        $inprocKey.Dispose()
    }
}

if ($registeredDll -and
    -not [string]::Equals(
        [IO.Path]::GetFullPath($registeredDll),
        [IO.Path]::GetFullPath($installedDll),
        [StringComparison]::OrdinalIgnoreCase
    )) {
    throw "The machine-wide COM registration points outside this installation. No registration or files were removed."
}

Write-SamoyedProgress 45 REMOVING_PROFILE

$moduleToImport = $null
if ($TsfModulePath -and (Test-Path -LiteralPath $TsfModulePath -PathType Leaf)) {
    $moduleToImport = (Resolve-Path -LiteralPath $TsfModulePath).Path
}
elseif (Test-Path -LiteralPath $installedModule -PathType Leaf) {
    $moduleToImport = $installedModule
}
elseif (Test-Path -LiteralPath (Join-Path $PSScriptRoot "user_tsf.psm1") -PathType Leaf) {
    $moduleToImport = Join-Path $PSScriptRoot "user_tsf.psm1"
}

$tsfModuleLoaded = $false
if ($moduleToImport) {
    try {
        Import-Module $moduleToImport -Force
        $tsfModuleLoaded = $true

        [SamoyedUserTsf]::Unregister($clsid, $profileGuid, [uint16]$langId)
    }
    catch {
        Write-Host "TSF profile unregistration reported an error; continuing with registry cleanup. $($_.Exception.Message)"
    }
    finally {
        if ($tsfModuleLoaded) {
            Remove-Module user_tsf -Force -ErrorAction SilentlyContinue
        }
    }
}
else {
    Write-Host "The TSF helper module was not found; continuing with registry cleanup."
}

$registryCleanupFailed = $false
foreach ($registryPath in @($tipRegistryPath, $clsidRegistryPath, $uninstallRegistryPath)) {
    $providerPath = "HKLM:\$registryPath"
    if (Test-Path -LiteralPath $providerPath) {
        try {
            Remove-Item -LiteralPath $providerPath -Recurse -Force -ErrorAction Stop
        }
        catch {
            $registryCleanupFailed = $true
            Write-Host "Could not remove registry key '$providerPath' ($($_.Exception.Message)). Run uninstall again after closing input applications."
        }
    }
}

Write-SamoyedProgress 80 REMOVING_FILES

$pendingFiles = @()
$ownedFileNames = @(
    "ime_tsf.dll",
    "samoyed-ime-settings.exe",
    "samoyed-ime-installer.exe",
    "samoyed-ime.ico",
    "samoyed-ime.png",
    "user_tsf.psm1",
    "uninstall_user.ps1",
    "activate_fallback.ps1",
    ".samoyed-ime-install.json"
)
$filesToRemove = @(
    foreach ($ownedName in $ownedFileNames) {
        Join-Path $installRoot $ownedName
    }
)
if (Test-Path -LiteralPath $installRoot -PathType Container) {
    foreach ($leftover in @(Get-ChildItem -LiteralPath $installRoot -Force -File)) {
        foreach ($ownedName in $ownedFileNames) {
            if ($leftover.Name.StartsWith("$ownedName.pending-delete")) {
                $filesToRemove += $leftover.FullName
                break
            }
        }
    }
}

foreach ($ownedFile in $filesToRemove) {
    if (Test-Path -LiteralPath $ownedFile -PathType Leaf) {
        $scheduledPath = Remove-OrScheduleFile $ownedFile
        if ($scheduledPath) {
            $pendingFiles += $scheduledPath
        }
    }
}

if (Test-Path -LiteralPath $installRoot -PathType Container) {
    $remainingFiles = @(Get-ChildItem -LiteralPath $installRoot -Force)
    $unexpectedFiles = @(
        $remainingFiles | Where-Object { $pendingFiles -notcontains $_.FullName }
    )
    if ($unexpectedFiles) {
        throw "TSF registration was removed, but unexpected files remain in '$installRoot'. They were not deleted. Run uninstall again after checking those files."
    }

    if ($remainingFiles.Count -gt 0) {
        # Delete the folder together with the scheduled files on restart.
        if (-not (Add-PendingDelete $installRoot)) {
            Write-Host "Could not schedule deletion of '$installRoot' on restart."
        }
    }
    else {
        Remove-Item -LiteralPath $installRoot -Force
    }
}

if ($registryCleanupFailed -and (Test-Path -LiteralPath "HKLM:\$clsidRegistryPath")) {
    throw "Some registry entries could not be removed because they may be in use. Close applications that use input methods and run uninstall again."
}

$completionMessage = "Samoyed IME was uninstalled from this computer."
if ($pendingFiles.Count -gt 0) {
    $completionMessage += " Files in use will be deleted on the next restart."
}
Write-Host $completionMessage
