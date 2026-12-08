# PowerShell 7+. Optional host callback receives one compact JSON line (no newline).
param(
    [string]$InputFile = (Join-Path $PSScriptRoot 'sample.ean13'),
    [scriptblock]$WriteFrame
)
$ErrorActionPreference = 'Stop'
$disable = $env:AGENT_BUDDY_DISABLE
if ([string]::IsNullOrWhiteSpace($disable)) { $disable = $env:DCC_BUDDY_DISABLE }
if (([string]$disable).Trim() -in ('1', 'true', 'yes', 'on')) { $WriteFrame = $null }

function Send-Status([string]$status) {
    if (!$script:WriteFrame) { return }
    try {
        $event = @{ type='status'; session='ean13'; status=$status; detail="$checked records checked" }
        if ($status -eq 'done') { $event.progress = 1 }
        $line = ConvertTo-Json @{ cmd='emit'; protocol_version=2; event=$event } -Depth 3 -Compress
        $null = & $script:WriteFrame $line
    } catch { $script:WriteFrame = $null } # Stop reporting, not the job.
}

# EAN-13 alternates weights 1 and 3, including the check digit.
$checked = $valid = 0
try {
    Get-Content -LiteralPath $InputFile | ForEach-Object {
        if ($_ -cmatch '^[0-9]{13}$') {
            $sum = 0
            for ($i = 0; $i -lt 13; $i++) { $sum += ([int][char]$_[$i] - 48) * (1 + 2 * ($i % 2)) }
            if ($sum % 10 -eq 0) { $valid++ }
        }
        $checked++
        if ($checked -eq 2) { Send-Status 'busy' }
    }
} catch { Send-Status 'failed'; throw }
Send-Status 'done'
"checked=$checked valid=$valid invalid=$($checked - $valid)"
