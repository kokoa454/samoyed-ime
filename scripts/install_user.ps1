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

foreach ($requiredFile in @($iconSource, $logoSource, $moduleSource, $uninstallerSource)) {
    if (-not (Test-Path -LiteralPath $requiredFile -PathType Leaf)) {
        throw "Required installer file was not found: $requiredFile"
    }
}

$clsidRegistryPath = "Software\Classes\CLSID\$clsid"
$inprocRegistryPath = "$clsidRegistryPath\InprocServer32"
$uninstallRegistryPath = "Software\Microsoft\Windows\CurrentVersion\Uninstall\SamoyedIME"
$existingInproc = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($inprocRegistryPath)

if ($existingInproc) {
    try {
        $registeredDll = $existingInproc.GetValue("")
        if ($registeredDll) {
            if ([string]::Equals(
                [IO.Path]::GetFullPath($registeredDll),
                [IO.Path]::GetFullPath($installRoot + "\ime_tsf.dll"),
                [StringComparison]::OrdinalIgnoreCase
            )) {
                throw "Samoyed IME is already installed for this computer. Uninstall it before reinstalling."
            }
            throw "A different Samoyed IME installation is registered at '$registeredDll'. Resolve it before installing."
        }
        throw "An incomplete Samoyed IME COM registration already exists. Resolve it before installing."
    }
    finally {
        $existingInproc.Dispose()
    }
}

$installRootExisted = Test-Path -LiteralPath $installRoot -PathType Container
if ($installRootExisted) {
    if (Test-Path -LiteralPath (Join-Path $installRoot ".samoyed-ime-install.json")) {
        throw "Samoyed IME files already exist. Uninstall it before reinstalling."
    }
    throw "The installation directory already exists but is not owned by this installer: $installRoot"
}

$installRoot = [IO.Path]::GetFullPath($installRoot)
$installedDll = Join-Path $installRoot "ime_tsf.dll"
$installedSettingsApp = Join-Path $installRoot "samoyed-ime-settings.exe"
$installedIcon = Join-Path $installRoot "samoyed-ime.ico"
$installedLogo = Join-Path $installRoot "samoyed-ime.png"
$installedModule = Join-Path $installRoot "user_tsf.psm1"
$installedUninstaller = Join-Path $installRoot "uninstall_user.ps1"
$installMarker = Join-Path $installRoot ".samoyed-ime-install.json"

$moduleLoaded = $false
try {
    Write-SamoyedProgress 35 COPYING
    New-Item -ItemType Directory -Path $installRoot -Force | Out-Null
    Copy-Item -LiteralPath $DllPath -Destination $installedDll -Force
    Copy-Item -LiteralPath $SettingsAppPath -Destination $installedSettingsApp -Force
    Copy-Item -LiteralPath $iconSource -Destination $installedIcon -Force
    Copy-Item -LiteralPath $logoSource -Destination $installedLogo -Force
    Copy-Item -LiteralPath $moduleSource -Destination $installedModule -Force
    Copy-Item -LiteralPath $uninstallerSource -Destination $installedUninstaller -Force

    $marker = [ordered]@{
        Product = "Samoyed IME"
        Clsid = $clsid
        Profile = $profileGuid
        InstallPath = $installRoot
    }
    $marker | ConvertTo-Json | Set-Content -LiteralPath $installMarker -Encoding UTF8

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
        foreach ($registryPath in @($uninstallRegistryPath, $clsidRegistryPath)) {
            $providerPath = "HKLM:\$registryPath"
            if (Test-Path -LiteralPath $providerPath) {
                try {
                    Remove-Item -LiteralPath $providerPath -Recurse -Force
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
        foreach ($ownedFile in @($installedDll, $installedSettingsApp, $installedIcon, $installedLogo, $installedModule, $installedUninstaller, $installMarker)) {
            if (Test-Path -LiteralPath $ownedFile -PathType Leaf) {
                try {
                    Remove-Item -LiteralPath $ownedFile -Force
                }
                catch {
                    Write-Warning "File rollback failed for '$ownedFile': $($_.Exception.Message)"
                    $rollbackFailed = $true
                }
            }
        }
        if (Test-Path -LiteralPath $installRoot -PathType Container) {
            $remaining = Get-ChildItem -LiteralPath $installRoot -Force
            if (-not $remaining) {
                try {
                    Remove-Item -LiteralPath $installRoot -Force
                }
                catch {
                    Write-Warning "Could not remove the empty installation directory: $($_.Exception.Message)"
                    $rollbackFailed = $true
                }
            }
        }
    }

    if ($rollbackFailed) {
        throw "Installation failed and rollback was incomplete. The remaining registration or files were kept to avoid a broken TSF entry. Original error: $($installError.Exception.Message)"
    }
    throw $installError
}

Write-Host "Samoyed IME was installed for this computer."
Write-Host "Select it from the Windows input method switcher to start using it."
Write-Host "Uninstall it from Windows Settings > Apps or run '$installedUninstaller'."
