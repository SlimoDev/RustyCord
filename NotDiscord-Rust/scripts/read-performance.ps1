# Read only the voluntary local performance report. Does not start NotDiscord.
[CmdletBinding()]
param(
    [ValidateSet('call','session')][string]$Kind = 'call',
    [string]$Directory = (Join-Path $env:LOCALAPPDATA 'NotDiscord\shared')
)
$ErrorActionPreference = 'Stop'
$name = if ($Kind -eq 'call') { 'notdiscord-call-performance.json' } else { 'notdiscord-performance.json' }
$path = Join-Path $Directory $name
if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "No saved performance report of this kind." }
if ((Get-Item -LiteralPath $path).Length -gt 65536) { throw "Report too large." }
try {
    $doc = Get-Content -Raw -Encoding UTF8 -LiteralPath $path | ConvertFrom-Json
    if ($doc.schema -ne 1 -or $doc.kind -ne $Kind -or $doc.version -notmatch '^\d+\.\d+\.\d+$') {
        throw 'Unsupported format.'
    }
    function Metric($range, $key, $unit) {
        if ($range.count -gt 0) { [math]::Round([double]$range.$key / $unit, 2) }
    }
    $result = foreach ($phase in 'overall','chat','background','connecting','voice','camera','viewing','sharing','duplex') {
        $row = if ($phase -eq 'overall') { $doc.stats.overall } else { $doc.stats.by_phase.$phase }
        if (!$row) { continue }
        [pscustomobject]@{
            version = [string]$doc.version
            kind = $Kind
            finished = [bool]$doc.finished
            elapsed_s = [math]::Round([double]$doc.duration_seconds,2)
            phase = $phase
            attempts = [long]$row.attempts
            valid_ram = [long]$row.resident_private_bytes.count
            min_mb = Metric $row.resident_private_bytes 'min' 1e6
            mean_mb = Metric $row.resident_private_bytes 'mean' 1e6
            peak_mb = Metric $row.resident_private_bytes 'peak' 1e6
            p95_mb = if ($phase -eq 'overall' -and $null -ne $doc.p95_private_resident_bytes) {
                [math]::Round([double]$doc.p95_private_resident_bytes / 1e6,2)
            }
            over_200_mb = [long]$row.over_target
            peak_commit_mb = Metric $row.commit_private_bytes 'peak' 1e6
            mean_cpu_percent = Metric $row.cpu_percent 'mean' 1
            ui_updates = [long]$row.ui.updates
            mean_ui_ms = if ($row.ui.updates) { [math]::Round([double]$row.ui.mean_ms,2) }
            peak_ui_ms = if ($row.ui.updates) { [math]::Round([double]$row.ui.peak_ms,2) }
            ui_over_16_ms = [long]$row.ui.over_16_67_ms
        }
    }
} catch {
    throw 'Invalid local performance report.'
}
$result
