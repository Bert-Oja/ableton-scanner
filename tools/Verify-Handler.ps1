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
#   6. Windows Search: copies the fixture into an indexed location (Documents),
#      waits for the indexer to crawl it and queries SYSTEMINDEX for the BPM and
#      track names (skip with -SkipSearch)
#
# Exit code: 0 = all checks passed, 1 = at least one failed.
#
# Usage:  .\Verify-Handler.ps1

[CmdletBinding()]
param(
    [switch]$SkipSearch
)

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

# 6. Windows Search index
if (-not $SkipSearch -and (Test-Path -LiteralPath $Fixture)) {
    $fixturePath = (Resolve-Path -LiteralPath $Fixture).Path
    $indexDir    = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'ableton-scanner-index-test'
    $indexFile   = Join-Path $indexDir 'Pistolet.als'
    New-Item -ItemType Directory -Path $indexDir -Force | Out-Null
    Copy-Item -LiteralPath $fixturePath -Destination $indexFile -Force
    (Get-Item -LiteralPath $indexFile).LastWriteTime = Get-Date

    $conn = $null
    try {
        $conn = New-Object System.Data.OleDb.OleDbConnection
        $conn.ConnectionString = "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';"
        $conn.Open()
    } catch {
        Check 'Windows Search SYSTEMINDEX query' $false $_.Exception.Message
        $conn = $null
    }

    if ($conn) {
        $sqlPath = $indexFile.Replace("'", "''")
        $found = $false
        $bpmIdx = $null
        $tracksIdx = $null
        $deadline = (Get-Date).AddSeconds(90)
        while (-not $found -and (Get-Date) -lt $deadline) {
            $cmd = $conn.CreateCommand()
            $cmd.CommandText = "SELECT System.Music.BeatsPerMinute, Ableton.TrackNames FROM SYSTEMINDEX WHERE System.ItemPathDisplay = '$sqlPath'"
            $r = $cmd.ExecuteReader()
            if ($r.Read()) {
                $found = $true
                $bpmIdx = $r.GetValue(0)
                $rawTracks = $r.GetValue(1)
                if ($rawTracks -is [System.Array]) {
                    $tracksIdx = (@($rawTracks) | ForEach-Object { "$_" }) -join ';'
                } else {
                    $tracksIdx = "$rawTracks"
                }
            }
            $r.Close()
            if (-not $found) { Start-Sleep -Seconds 2 }
        }
        $conn.Close()

        $detail = 'not found in SYSTEMINDEX after 90s; is Documents in an indexed location?'
        if ($found) { $detail = $indexFile }
        Check 'Windows Search indexed the .als file' $found $detail
        if ($found) {
            Check 'Windows Search BPM = 73' ("$bpmIdx" -eq '73') "got [$bpmIdx]"
            $expectedIdx = 'Sample;Drums;3-Isley Brothers - Footsteps In The Dark;SAMPLE BUSS;DRUMBUSS'
            Check 'Windows Search track names' ($tracksIdx -eq $expectedIdx) "got [$tracksIdx]"
        }

        # Clean up the copy so Documents does not keep test junk.
        Remove-Item -LiteralPath $indexFile -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath $indexDir -Force -ErrorAction SilentlyContinue
    }
} elseif ($SkipSearch) {
    Write-Output "SKIP  Windows Search check (-SkipSearch)"
}

if ($script:failed -gt 0) {
    Write-Output ""
    Write-Output "$($script:failed) check(s) failed."
    exit 1
}
Write-Output ""
Write-Output "All checks passed."
exit 0
