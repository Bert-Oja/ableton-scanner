# uninstall.ps1 - remove the ableton-scanner .als property handler
#
# Run elevated (Administrator). What it does:
#   1. Stops processes that have the handler DLL loaded.
#   2. Runs regsvr32 /u on the registered DLL. DllUnregisterServer removes the
#      CLSID keys, the PropertyHandlers\.als registration, the PreviewDetails /
#      InfoTip values and unregisters the property schema.
#   3. Removes %ProgramFiles%\ableton-scanner\.
#   4. Restarts Explorer.

[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'ableton-scanner')
)

$ErrorActionPreference = 'Stop'

$DllName = 'als_handler.dll'
$Clsid   = '{5F156EEC-4C31-492C-BB45-4A21D14E5C0B}'

$HandlerKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\PropertySystem\PropertyHandlers\.als'
$ClsidKey   = "Registry::HKEY_CLASSES_ROOT\CLSID\$Clsid\InprocServer32"

if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "This script must be run as Administrator."
    exit 1
}

function Stop-HandlerHosts {
    foreach ($name in @('explorer', 'prevhost', 'PowerToys.Peek.UI', 'SearchProtocolHost', 'SearchFilterHost')) {
        Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 600
}

Write-Host "Stopping processes that load the handler ..."
Stop-HandlerHosts

# Find the DLL the handler is actually registered from (may not be InstallDir,
# e.g. when a dev build was registered directly).
$registeredDll = $null
if (Test-Path $ClsidKey) {
    $registeredDll = (Get-ItemProperty -Path $ClsidKey -ErrorAction SilentlyContinue).'(default)'
}
if (-not $registeredDll) {
    $registeredDll = Join-Path $InstallDir $DllName
}

if (Test-Path -LiteralPath $registeredDll) {
    Write-Host "Unregistering $registeredDll ..."
    $proc = Start-Process regsvr32.exe -ArgumentList '/u', "`"$registeredDll`"" -Wait -PassThru
    if ($proc.ExitCode -ne 0) {
        Write-Warning "regsvr32 /u returned exit code $($proc.ExitCode)"
    }
} else {
    Write-Warning "Registered DLL not found on disk: $registeredDll"
}

if (Test-Path -LiteralPath $InstallDir) {
    Write-Host "Removing $InstallDir ..."
    Remove-Item -LiteralPath $InstallDir -Recurse -Force
}

Write-Host "Restarting Explorer ..."
Start-Process explorer.exe

Write-Host ""
Write-Host "ableton-scanner uninstalled."
