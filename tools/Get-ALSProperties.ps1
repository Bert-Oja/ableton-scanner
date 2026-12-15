# Get-ALSProperties.ps1 - read the properties the .als property handler exposes
# for a file, through the real shell property system (same path Explorer uses).
#
# Usage:
#   .\Get-ALSProperties.ps1 -Path "C:\path\to\set.als"
#   .\Get-ALSProperties.ps1 -Path "...\set.als" -ExpectBpm 128 -ExpectTracks "Drums;Bass;Lead"
#
# Exit codes: 0 = ok (and matches expectations if given), 1 = expectation failed,
#             2 = item not found.

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Path,
    [string]$ExpectBpm,
    [string]$ExpectTracks   # semicolon-separated
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Path)) {
    Write-Error "File not found: $Path"
    exit 2
}

$Path = (Resolve-Path -LiteralPath $Path).Path
$shell  = New-Object -ComObject Shell.Application
$folder = $shell.Namespace((Split-Path -Parent $Path))
$item   = $folder.ParseName((Split-Path -Leaf $Path))
if (-not $item) {
    Write-Error "Shell item not found: $Path"
    exit 2
}

$bpm    = $item.ExtendedProperty('System.Music.BeatsPerMinute')
$tracks = @($item.ExtendedProperty('Ableton.TrackNames'))

Write-Output "System.Music.BeatsPerMinute = [$bpm]"
Write-Output "Ableton.TrackNames          = [$($tracks -join '; ')]"

if ($PSBoundParameters.ContainsKey('ExpectBpm') -and "$bpm" -ne "$ExpectBpm") {
    Write-Error "BPM mismatch: expected [$ExpectBpm], got [$bpm]"
    exit 1
}
if ($PSBoundParameters.ContainsKey('ExpectTracks')) {
    $joined = $tracks -join ';'
    if ($joined -ne $ExpectTracks) {
        Write-Error "Track names mismatch: expected [$ExpectTracks], got [$joined]"
        exit 1
    }
}
exit 0
