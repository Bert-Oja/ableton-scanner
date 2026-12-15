# install.ps1 - install the ableton-scanner property handler for .als files
#
# Run elevated (Administrator). What it does:
#   1. Stops processes that have the handler DLL loaded (Explorer, PowerToys
#      Peek, preview hosts) so the DLL can be replaced.
#   2. If our handler is registered from a different location (e.g. a dev
#      build), unregisters that copy first.
#   3. Copies als_handler.dll + ableton.propdesc (+ these scripts) to
#      %ProgramFiles%\ableton-scanner\.
#   4. Runs regsvr32 on the installed DLL. DllRegisterServer writes the CLSID,
#      PropertyHandlers\.als, the property schema and the PreviewDetails /
#      InfoTip property lists, and notifies the shell.
#   5. Restarts Explorer.
#
# Usage:
#   .\install.ps1                       # source = script dir, else repo target\release
#   .\install.ps1 -SourceDir "C:\path\to\build"

[CmdletBinding()]
param(
    [string]$SourceDir = ""
)

$ErrorActionPreference = 'Stop'

$InstallDir  = Join-Path $env:ProgramFiles 'ableton-scanner'
$DllName     = 'als_handler.dll'
$PropdescName = 'ableton.propdesc'
$Clsid       = '{5F156EEC-4C31-492C-BB45-4A21D14E5C0B}'

$HandlerKey  = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\PropertySystem\PropertyHandlers\.als'
$ClsidKey    = "Registry::HKEY_CLASSES_ROOT\CLSID\$Clsid\InprocServer32"

# --- Check admin ---
$identity  = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]$identity
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "This script must be run as Administrator."
    exit 1
}

# --- Resolve source directory ---
if (-not $SourceDir) {
    if (Test-Path (Join-Path $PSScriptRoot $DllName)) {
        $SourceDir = $PSScriptRoot
    } else {
        $SourceDir = Join-Path $PSScriptRoot '..\target\x86_64-pc-windows-msvc\release'
    }
}
$SourceDir = (Resolve-Path -LiteralPath $SourceDir).Path
$srcDll      = Join-Path $SourceDir $DllName
$srcPropdesc = Join-Path $SourceDir $PropdescName
if (-not (Test-Path -LiteralPath $srcDll))      { Write-Error "DLL not found: $srcDll"; exit 1 }
if (-not (Test-Path -LiteralPath $srcPropdesc)) { Write-Error "Property schema not found: $srcPropdesc"; exit 1 }

function Stop-HandlerHosts {
    foreach ($name in @('explorer', 'prevhost', 'PowerToys.Peek.UI', 'SearchProtocolHost', 'SearchFilterHost')) {
        Get-Process -Name $name -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 600
}

function Get-RegisteredDllPath {
    # Returns the DLL path currently registered for our CLSID, if any.
    if (-not (Test-Path $HandlerKey)) { return $null }
    $cur = (Get-ItemProperty -Path $HandlerKey -ErrorAction SilentlyContinue).'(default)'
    if ($cur -ne $Clsid) { return $null }
    if (-not (Test-Path $ClsidKey)) { return $null }
    return (Get-ItemProperty -Path $ClsidKey -ErrorAction SilentlyContinue).'(default)'
}

# --- Stop processes holding the DLL ---
Write-Host "Stopping processes that load the handler ..."
Stop-HandlerHosts

# --- Unregister a copy registered from a different path ---
$installedDll = Join-Path $InstallDir $DllName
$oldDll = Get-RegisteredDllPath
if ($oldDll -and ($oldDll -ine $installedDll)) {
    Write-Host "Unregistering previous copy: $oldDll"
    if (Test-Path -LiteralPath $oldDll) {
        $p = Start-Process regsvr32.exe -ArgumentList '/u', '/s', "`"$oldDll`"" -Wait -PassThru
        if ($p.ExitCode -ne 0) { Write-Warning "regsvr32 /u on old copy returned $($p.ExitCode)" }
    }
    Start-Sleep -Milliseconds 300
}

# --- Copy files ---
Write-Host "Installing to $InstallDir ..."
if (-not (Test-Path -LiteralPath $InstallDir)) {
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
}
Copy-Item -LiteralPath $srcDll      -Destination $installedDll -Force
Copy-Item -LiteralPath $srcPropdesc -Destination (Join-Path $InstallDir $PropdescName) -Force
foreach ($s in @('install.ps1', 'uninstall.ps1')) {
    $src = Join-Path $PSScriptRoot $s
    if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $InstallDir $s) -Force }
}

# --- Register ---
Write-Host "Registering handler ..."
$proc = Start-Process regsvr32.exe -ArgumentList '/s', "`"$installedDll`"" -Wait -PassThru
if ($proc.ExitCode -ne 0) {
    Write-Error "regsvr32 failed (exit code $($proc.ExitCode))."
    exit $proc.ExitCode
}

# --- Restart the search service so the indexer re-crawls with the handler ---
Write-Host "Restarting Windows Search service ..."
try { Restart-Service -Name WSearch -Force -ErrorAction Stop }
catch { Write-Warning "Could not restart Windows Search: $($_.Exception.Message)" }

# --- Restart Explorer ---
Write-Host "Restarting Explorer ..."
Start-Process explorer.exe

Write-Host ""
Write-Host "ableton-scanner installed."
Write-Host "  Location : $InstallDir"
Write-Host "  Verify   : tools\Verify-Handler.ps1"
Write-Host "  Uninstall: $InstallDir\uninstall.ps1 (elevated)"
