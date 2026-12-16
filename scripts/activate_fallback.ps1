param(
    [string]$TsfModulePath
)

$ErrorActionPreference = "Stop"

$clsid = "{cedc333b-8783-4e6e-9bf5-45310d7bffae}"
$profileGuid = "{d75a0971-4669-49ea-8ffe-42dc31386891}"
$langId = 0x0411

$moduleToImport = $null
if ($TsfModulePath -and (Test-Path -LiteralPath $TsfModulePath -PathType Leaf)) {
    $moduleToImport = (Resolve-Path -LiteralPath $TsfModulePath).Path
}
elseif (Test-Path -LiteralPath (Join-Path $PSScriptRoot "user_tsf.psm1") -PathType Leaf) {
    $moduleToImport = Join-Path $PSScriptRoot "user_tsf.psm1"
}

if (-not $moduleToImport) {
    exit 1
}

Import-Module $moduleToImport -Force
try {
    $activated = [SamoyedUserTsf]::ActivateFallbackProfile(
        $clsid, $profileGuid, [uint16]$langId)
    if ($activated) {
        exit 0
    }
    exit 1
}
catch {
    exit 1
}
finally {
    Remove-Module user_tsf -Force -ErrorAction SilentlyContinue
}
