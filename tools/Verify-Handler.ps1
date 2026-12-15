# Verify-Handler.ps1 - assert the ableton-scanner .als property handler is
# installed and working.
#
# Checks (each prints PASS/FAIL):
#   1. HKLM PropertyHandlers\.als points at our CLSID
#   2. InprocServer32 DLL exists, ThreadingModel = Apartment
#   3. ableton.propdesc schema is registered and the file exists
#   4. SystemFileAssociations\.als PreviewDetails / InfoTip list our properties
#   5. Behaviour: reads a real fixture through the shell property system
#      (tests\fixtures\Pistolet.als, when present) and compares with the
#      expected BPM and track names
#
# Exit code: 0 = all checks passed, 1 = at least one failed.
#
# Usage:  .\Verify-Handler.ps1

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$Clsid       = '{5F156EEC-4C31-492C-BB45-4A21D14E5C0B}'
$HandlerKey  = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\PropertySystem\PropertyHandlers\.als'
$ClsidKey    = "Registry::HKEY_CLASSES_ROOT\CLSID\$Clsid\InprocServer32"
$SchemaRoot  = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\PropertySystem\PropertySchema'
$SfaKey      = 'Registry::HKEY_CLASSES_ROOT\SystemFileAssociations\.als'
$Fixture     = Join-Path $PSScriptRoot '..\tests\fixtures\Pistolet.als'

$script:failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    if ($ok) {
        Write-Output ("PASS  {0}{1}" -f $name, $(if ($detail) { "  [$detail]" } else { '' }))
    } else {
        $script:failed++
        Write-Output ("FAIL  {0}{1}" -f $name, $(if ($detail) { "  [$detail]" } else { '' }))
    }
}

# 1. Property handler registration
$handler = $null
if (Test-Path $HandlerKey) {
    $handler = (Get-ItemProperty -Path $HandlerKey -ErrorAction SilentlyContinue).'(default)'
}
Check 'PropertyHandlers\.als = CLSID' ($handler -eq $Clsid) "got [$handler]"

# 2. InprocServer32
$dll = $null
if (Test-Path $ClsidKey) {
    $dll = (Get-ItemProperty -Path $ClsidKey -ErrorAction SilentlyContinue).'(default)'
}
Check 'InprocServer32 DLL exists' ([bool]$dll -and (Test-Path -LiteralPath $dll)) "got [$dll]"
$tm = $null
if (Test-Path $ClsidKey) {
    $tm = (Get-ItemProperty -Path $ClsidKey -ErrorAction SilentlyContinue).'ThreadingModel'
}
Check 'InprocServer32 ThreadingModel = Apartment' ($tm -eq 'Apartment') "got [$tm]"

# 3. Property schema
$schemaOk = $false
$schemaDetail = 'not registered'
if (Test-Path $SchemaRoot) {
    foreach ($child in Get-ChildItem -Path $SchemaRoot -ErrorAction SilentlyContinue) {
        $props = Get-ItemProperty -Path $child.PSPath -ErrorAction SilentlyContinue
        if ($props.URI -eq 'ableton.propdesc') {
            $path = $props.'(default)'
            $schemaOk = [bool]$path -and (Test-Path -LiteralPath $path)
            $schemaDetail = "URI=ableton.propdesc path=$path"
            break
        }
    }
}
Check 'property schema ableton.propdesc registered' $schemaOk $schemaDetail

# 4. Property lists on SystemFileAssociations\.als
$pd = $null; $it = $null
if (Test-Path $SfaKey) {
    $sfa = Get-ItemProperty -Path $SfaKey -ErrorAction SilentlyContinue
    $pd = $sfa.'PreviewDetails'
    $it = $sfa.'InfoTip'
}
Check 'PreviewDetails lists both properties' (
    [bool]$pd -and $pd -like '*System.Music.BeatsPerMinute*' -and $pd -like '*Ableton.TrackNames*'
) "got [$pd]"
Check 'InfoTip lists both properties' (
    [bool]$it -and $it -like '*System.Music.BeatsPerMinute*' -and $it -like '*Ableton.TrackNames*'
) "got [$it]"

# 5. Behaviour through the shell property system
if (Test-Path -LiteralPath $Fixture) {
    $fixturePath = (Resolve-Path -LiteralPath $Fixture).Path
    $shell  = New-Object -ComObject Shell.Application
    $folder = $shell.Namespace((Split-Path -Parent $fixturePath))
    $item   = $folder.ParseName((Split-Path -Leaf $fixturePath))

    $bpm = $item.ExtendedProperty('System.Music.BeatsPerMinute')
    Check 'Pistolet.als BPM' ("$bpm" -eq '73') "got [$bpm], want [73]"

    $raw = $item.ExtendedProperty('Ableton.TrackNames')
    if ($null -eq $raw) { $tracks = @() } else { $tracks = @($raw) | ForEach-Object { "$_" } }
    $joined = $tracks -join ';'
    $expected = 'Sample;Drums;3-Isley Brothers - Footsteps In The Dark;SAMPLE BUSS;DRUMBUSS'
    Check 'Pistolet.als track names' ($joined -eq $expected) "got [$joined]"
} else {
    Write-Output "SKIP  Pistolet.als behaviour check (fixture not present)"
}

if ($script:failed -gt 0) {
    Write-Output ""
    Write-Output "$($script:failed) check(s) failed."
    exit 1
}
Write-Output ""
Write-Output "All checks passed."
exit 0
