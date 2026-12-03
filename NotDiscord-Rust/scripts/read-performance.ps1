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
    if ($doc.schema -notin 1,2 -or $doc.kind -ne $Kind -or $doc.version -notmatch '^\d+\.\d+\.\d+$') {
        throw 'Unsupported format.'
    }
    function Metric($range, $key, $unit) {
        if ($range.count -gt 0) { [math]::Round([double]$range.$key / $unit, 2) }
    }
    function RoundMetric($value, $unit = 1) {
        if ($null -ne $value) { [math]::Round([double]$value / $unit, 2) }
    }
    function Recovery($row) {
        if ($null -ne $row) {
            [pscustomobject]@{
                phase = [string]$row.phase
                status = [string]$row.status
                baseline_mb = RoundMetric $row.baseline_bytes 1e6
                threshold_mb = RoundMetric $row.threshold_bytes 1e6
                observed_s = RoundMetric $row.observed_seconds
                recovery_s = RoundMetric $row.recovery_seconds
            }
        }
    }
    $result = foreach ($phase in 'overall','chat','background','connecting','voice','camera','viewing','sharing','duplex') {
        $row = if ($phase -eq 'overall') { $doc.stats.overall } else { $doc.stats.by_phase.$phase }
        if (!$row) { continue }
        $p95 = if ($doc.schema -eq 2) {
            $row.p95_private_resident_bytes
        } elseif ($phase -eq 'overall') {
            $doc.p95_private_resident_bytes
        }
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
            p95_mb = RoundMetric $p95 1e6
            over_200_mb = [long]$row.over_target
            observed_s = RoundMetric $row.observed_seconds
            estimated_over_200_s = if ($row.observed_seconds -gt 0) { RoundMetric $row.over_target_seconds }
            longest_over_200_s = if ($row.observed_seconds -gt 0) { RoundMetric $row.longest_over_target_seconds }
            peak_client_ram_mb = Metric $row.client_private_resident_bytes 'peak' 1e6
            peak_media_ram_mb = Metric $row.media_private_resident_bytes 'peak' 1e6
            peak_client_commit_mb = Metric $row.client_private_commit_bytes 'peak' 1e6
            peak_media_commit_mb = Metric $row.media_private_commit_bytes 'peak' 1e6
            peak_commit_mb = Metric $row.commit_private_bytes 'peak' 1e6
            mean_cpu_percent = Metric $row.cpu_percent 'mean' 1
            mean_client_cpu_percent = Metric $row.client_cpu_percent 'mean' 1
            mean_media_cpu_percent = Metric $row.media_cpu_percent 'mean' 1
            share_stopped = if ($phase -eq 'overall') { Recovery $doc.recovery.share_stopped }
            call_ended = if ($phase -eq 'overall') { Recovery $doc.recovery.call_ended }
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
