param(
    [string]$DllPath,
    [string]$SettingsAppPath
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
        if (Add-PendingDelete $Path) {
            return $Path
        }

        $pendingPath = "$Path.pending-delete"
        Move-Item -LiteralPath $Path -Destination $pendingPath -Force -ErrorAction Stop
        $null = Add-PendingDelete $pendingPath

        return $pendingPath
    }
}

function Copy-ReplacingLockedFile {
    param(
        [string]$Source,
        [string]$Destination
    )

    try {
        Copy-Item -LiteralPath $Source -Destination $Destination -Force -ErrorAction Stop
        return ""
    }
    catch {
        if (-not (Test-Path -LiteralPath $Destination -PathType Leaf)) {
            throw
        }

        $backupPath = "$Destination.pending-delete"
        if (Test-Path -LiteralPath $backupPath) {
            $backupPath = "$Destination.pending-delete-" + [Guid]::NewGuid().ToString("N").Substring(0, 8)
        }

        Move-Item -LiteralPath $Destination -Destination $backupPath -Force -ErrorAction Stop
        $null = Add-PendingDelete $backupPath
        Copy-Item -LiteralPath $Source -Destination $Destination -Force -ErrorAction Stop

        return $backupPath
    }
}

$clsid = "{cedc333b-8783-4e6e-9bf5-45310d7bffae}"
$profileGuid = "{d75a0971-4669-49ea-8ffe-42dc31386891}"
$langId = 0x0411

if (-not [Environment]::Is64BitProcess) {
    throw "Run this installer from 64-bit PowerShell."
}

if (-not $env:ProgramFiles) {
    throw "ProgramFiles is not available."
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "Samoyed IME must be installed with administrator privileges. Start the GUI installer and accept the UAC prompt."
}

Write-SamoyedProgress 5 PREPARING

$installRoot = Join-Path $env:ProgramFiles "SamoyedIME"
$installRoot = [IO.Path]::GetFullPath($installRoot)
$repositoryRoot = Split-Path -Parent $PSScriptRoot

if (-not $DllPath) {
    $DllPath = Join-Path $repositoryRoot "target\release\ime_tsf.dll"
    if (-not (Test-Path -LiteralPath $DllPath -PathType Leaf)) {
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            throw "Release DLL not found and cargo is unavailable. Build with cargo or pass -DllPath."
        }

        Write-SamoyedProgress 15 BUILDING
        Push-Location $repositoryRoot
        try {
            & cargo build --release -p ime_tsf
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build --release -p ime_tsf failed with exit code $LASTEXITCODE."
            }
        }
        finally {
            Pop-Location
        }
    }
}

$DllPath = (Resolve-Path -LiteralPath $DllPath -ErrorAction Stop).Path
if (-not $SettingsAppPath) {
    $SettingsAppPath = Join-Path $repositoryRoot "target\release\samoyed-ime-installer.exe"
    if (-not (Test-Path -LiteralPath $SettingsAppPath -PathType Leaf)) {
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            throw "Settings app executable was not found and cargo is unavailable. Build with cargo or pass -SettingsAppPath."
        }

        Write-SamoyedProgress 20 BUILDING
        Push-Location $repositoryRoot
        try {
            & cargo build --release -p ime_installer --bin samoyed-ime-installer
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build --release -p ime_installer --bin samoyed-ime-installer failed with exit code $LASTEXITCODE."
            }
        }
        finally {
            Pop-Location
        }
    }
}
if (-not (Test-Path -LiteralPath $SettingsAppPath -PathType Leaf)) {
    throw "Settings app executable was not found: $SettingsAppPath"
}
$SettingsAppPath = (Resolve-Path -LiteralPath $SettingsAppPath -ErrorAction Stop).Path
$iconSource = Join-Path $PSScriptRoot "samoyed-ime.ico"
$logoSource = Join-Path $PSScriptRoot "samoyed-ime.png"
$moduleSource = Join-Path $PSScriptRoot "user_tsf.psm1"
$uninstallerSource = Join-Path $PSScriptRoot "uninstall_user.ps1"
$fallbackScriptSource = Join-Path $PSScriptRoot "activate_fallback.ps1"

foreach ($requiredFile in @($iconSource, $logoSource, $moduleSource, $uninstallerSource, $fallbackScriptSource)) {
    if (-not (Test-Path -LiteralPath $requiredFile -PathType Leaf)) {
        throw "Required installer file was not found: $requiredFile"
    }
}

$clsidRegistryPath = "Software\Classes\CLSID\$clsid"
$inprocRegistryPath = "$clsidRegistryPath\InprocServer32"
$tipRegistryPath = "Software\Microsoft\CTF\TIP\$clsid"
$uninstallRegistryPath = "Software\Microsoft\Windows\CurrentVersion\Uninstall\SamoyedIME"
$installedDll = Join-Path $installRoot "ime_tsf.dll"
$installedSettingsApp = Join-Path $installRoot "samoyed-ime-settings.exe"
$installedInstallerApp = Join-Path $installRoot "samoyed-ime-installer.exe"
$installedIcon = Join-Path $installRoot "samoyed-ime.ico"
$installedLogo = Join-Path $installRoot "samoyed-ime.png"
$installedModule = Join-Path $installRoot "user_tsf.psm1"
$installedUninstaller = Join-Path $installRoot "uninstall_user.ps1"
$installedFallbackScript = Join-Path $installRoot "activate_fallback.ps1"
$installMarker = Join-Path $installRoot ".samoyed-ime-install.json"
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

$registeredDll = $null
$existingInproc = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($inprocRegistryPath)
if ($existingInproc) {
    try {
        $registeredDll = $existingInproc.GetValue("")
    }
    finally {
        $existingInproc.Dispose()
    }
}

if ($registeredDll -and
    -not [string]::Equals(
        [IO.Path]::GetFullPath($registeredDll),
        [IO.Path]::GetFullPath($installedDll),
        [StringComparison]::OrdinalIgnoreCase
    )) {
    throw "A different Samoyed IME installation is registered at '$registeredDll'. Resolve it before installing."
}

$wasInstalled = [bool]$registeredDll -or (Test-Path -LiteralPath $installMarker -PathType Leaf)

if ((Test-Path -LiteralPath $installRoot -PathType Container) -and -not $wasInstalled) {
    $foreignFiles = @(
        Get-ChildItem -LiteralPath $installRoot -Force | Where-Object {
            $name = $_.Name
            $isOwned = $ownedFileNames -contains $name
            if (-not $isOwned) {
                foreach ($ownedName in $ownedFileNames) {
                    if ($name.StartsWith("$ownedName.pending-delete")) {
                        $isOwned = $true
                        break
                    }
                }
            }
            -not $isOwned
        }
    )
    if ($foreignFiles) {
        throw "The installation directory already exists but is not owned by this installer: $installRoot"
    }
}

$moduleLoaded = $false
$pendingBackups = @()
try {
    Write-SamoyedProgress 35 COPYING
    New-Item -ItemType Directory -Path $installRoot -Force | Out-Null

    foreach ($leftover in @(Get-ChildItem -LiteralPath $installRoot -Force -File)) {
        $isPendingLeftover = $false
        foreach ($ownedName in $ownedFileNames) {
            if ($leftover.Name.StartsWith("$ownedName.pending-delete")) {
                $isPendingLeftover = $true
                break
            }
        }
        if ($isPendingLeftover) {
            $null = Remove-OrScheduleFile $leftover.FullName
        }
    }

    $dllBackup = Copy-ReplacingLockedFile $DllPath $installedDll
    if ($dllBackup) {
        $pendingBackups += @{ Destination = $installedDll; Backup = $dllBackup }
    }
    $settingsBackup = Copy-ReplacingLockedFile $SettingsAppPath $installedSettingsApp
    if ($settingsBackup) {
        $pendingBackups += @{ Destination = $installedSettingsApp; Backup = $settingsBackup }
    }
    $installerBackup = Copy-ReplacingLockedFile $SettingsAppPath $installedInstallerApp
    if ($installerBackup) {
        $pendingBackups += @{ Destination = $installedInstallerApp; Backup = $installerBackup }
    }
    $null = Copy-ReplacingLockedFile $iconSource $installedIcon
    $null = Copy-ReplacingLockedFile $logoSource $installedLogo
    $null = Copy-ReplacingLockedFile $moduleSource $installedModule
    $null = Copy-ReplacingLockedFile $uninstallerSource $installedUninstaller
    $null = Copy-ReplacingLockedFile $fallbackScriptSource $installedFallbackScript

    Write-SamoyedProgress 55 REGISTERING
    $baseKey = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($clsidRegistryPath)
    if (-not $baseKey) {
        throw "Could not create the machine-wide COM registration."
    }
    try {
        $baseKey.SetValue("", "Samoyed IME", [Microsoft.Win32.RegistryValueKind]::String)
    }
    finally {
        $baseKey.Dispose()
    }

    $inprocKey = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($inprocRegistryPath)
    if (-not $inprocKey) {
        throw "Could not create the machine-wide COM server registration."
    }
    try {
        $inprocKey.SetValue("", $installedDll, [Microsoft.Win32.RegistryValueKind]::String)
        $inprocKey.SetValue("ThreadingModel", "Apartment", [Microsoft.Win32.RegistryValueKind]::String)
    }
    finally {
        $inprocKey.Dispose()
    }

    Import-Module $installedModule -Force
    $moduleLoaded = $true
    Write-SamoyedProgress 75 REGISTERING
    [SamoyedUserTsf]::Register($clsid, $profileGuid, [uint16]$langId, $installedIcon)

    Write-SamoyedProgress 90 FINALIZING
    $uninstallKey = [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey($uninstallRegistryPath)
    if (-not $uninstallKey) {
        throw "Could not create the machine-wide uninstall entry."
    }
    try {
        $uninstallKey.SetValue("DisplayName", "Samoyed IME", [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallKey.SetValue("DisplayVersion", "0.1.0", [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallKey.SetValue("Publisher", "Samoyed IME", [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallKey.SetValue("DisplayIcon", $installedIcon, [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallKey.SetValue("InstallLocation", $installRoot, [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallCommand = "`"$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe`" -NoProfile -ExecutionPolicy Bypass -File `"$installedUninstaller`""
        $uninstallKey.SetValue("UninstallString", $uninstallCommand, [Microsoft.Win32.RegistryValueKind]::String)
        $uninstallKey.SetValue("NoModify", 1, [Microsoft.Win32.RegistryValueKind]::DWord)
        $uninstallKey.SetValue("NoRepair", 1, [Microsoft.Win32.RegistryValueKind]::DWord)
    }
    finally {
        $uninstallKey.Dispose()
    }

    $marker = [ordered]@{
        Product = "Samoyed IME"
        Clsid = $clsid
        Profile = $profileGuid
        InstallPath = $installRoot
    }
    $marker | ConvertTo-Json | Set-Content -LiteralPath $installMarker -Encoding UTF8
}
catch {
    $installError = $_
    $rollbackFailed = $false

    if ($moduleLoaded) {
        try {
            [SamoyedUserTsf]::Unregister($clsid, $profileGuid, [uint16]$langId)
        }
        catch {
            Write-Warning "TSF rollback failed: $($_.Exception.Message)"
            $rollbackFailed = $true
        }
    }

    if (-not $rollbackFailed) {
        foreach ($registryPath in @($uninstallRegistryPath, $clsidRegistryPath, $tipRegistryPath)) {
            $providerPath = "HKLM:\$registryPath"
            if (Test-Path -LiteralPath $providerPath) {
                try {
                    Remove-Item -LiteralPath $providerPath -Recurse -Force -ErrorAction Stop
                }
                catch {
                    Write-Warning "Registry rollback failed for '$registryPath': $($_.Exception.Message)"
                    $rollbackFailed = $true
                    break
                }
            }
        }
    }

    if (-not $rollbackFailed) {
        foreach ($ownedFile in @($installedDll, $installedSettingsApp, $installedInstallerApp, $installedIcon, $installedLogo, $installedModule, $installedUninstaller, $installedFallbackScript, $installMarker)) {
            if (Test-Path -LiteralPath $ownedFile -PathType Leaf) {
                try {
                    $null = Remove-OrScheduleFile $ownedFile
                }
                catch {
                    Write-Warning "File rollback failed for '$ownedFile': $($_.Exception.Message)"
                    $rollbackFailed = $true
                }
            }
        }

        foreach ($pendingBackup in $pendingBackups) {
            $backupPath = $pendingBackup.Backup
            $destinationPath = $pendingBackup.Destination
            if ((Test-Path -LiteralPath $backupPath -PathType Leaf) -and
                -not (Test-Path -LiteralPath $destinationPath -PathType Leaf)) {
                try {
                    Move-Item -LiteralPath $backupPath -Destination $destinationPath -Force -ErrorAction Stop
                }
                catch {
                    Write-Warning "Failed to restore '$destinationPath': $($_.Exception.Message)"
                    $rollbackFailed = $true
                }
            }
        }

        if ((Test-Path -LiteralPath $installRoot -PathType Container) -and -not $rollbackFailed) {
            $remaining = @(Get-ChildItem -LiteralPath $installRoot -Force)
            if ($remaining.Count -eq 0) {
                Remove-Item -LiteralPath $installRoot -Force -ErrorAction SilentlyContinue
            }
        }
    }

    if ($rollbackFailed) {
        throw "Installation failed and rollback was incomplete. Run the installer again to repair the installation. Original error: $($installError.Exception.Message)"
    }
    throw $installError
}

Write-Host "Samoyed IME was installed for this computer."
Write-Host "Select it from the Windows input method switcher to start using it."
Write-Host "Uninstall it from Windows Settings > Apps or run '$installedUninstaller'."
