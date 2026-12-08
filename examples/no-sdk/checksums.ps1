# PowerShell 7+. Task output is independent of Buddy.
param([string]$InputFile = (Join-Path $PSScriptRoot 'sample.ean13'))
$ErrorActionPreference = 'Stop'

# Probe only the explicitly configured numeric loopback HTTP origin, once.
$bridge = $null
$http = $null
$candidate = $env:AGENT_BUDDY_HTTP_URL
if ($env:AGENT_BUDDY_DISABLE -notin ('1','true','yes') -and
    $candidate -cmatch '\Ahttp://(?:127\.0\.0\.1|\[::1\]):([1-9][0-9]{0,4})/?\z' -and [int]$Matches[1] -le 65535) {
    try {
        $candidate = $candidate.TrimEnd('/')
        $handler = [Net.Http.HttpClientHandler]::new()
        $handler.AllowAutoRedirect = $false; $handler.UseProxy = $false
        $http = [Net.Http.HttpClient]::new($handler)
        $http.Timeout = [TimeSpan]::FromSeconds(1); $http.MaxResponseContentBufferSize = 8192
        $h = $http.GetStringAsync("$candidate/v1/health").GetAwaiter().GetResult() | ConvertFrom-Json
        if ($h.ok -is [bool] -and $h.ok -and $h.service -ceq 'agent-buddy' -and
            ($h.protocol_version -is [long] -or $h.protocol_version -is [int]) -and $h.protocol_version -eq 1 -and
            $h.event_types -is [array] -and $h.event_types -ccontains 'progress') { $bridge = $candidate }
    } catch { } # Offline or incompatible? Continue the actual task.
}

function Send-Progress([int]$count, [string]$status) {
    if (!$script:bridge) { return }
    try {
        $event = @{ type='progress'; agent_id='example-pwsh'; task_id='ean13'; unit='records'; completed=$count; status=$status }
        if ($status -eq 'succeeded') { $event.total = $count }
        $content = [Net.Http.StringContent]::new((ConvertTo-Json $event -Compress), [Text.Encoding]::UTF8, 'application/json')
        $response = $http.PostAsync("$script:bridge/v1/emit", $content).GetAwaiter().GetResult()
        $ack = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json
        if (!$response.IsSuccessStatusCode -or $ack.ok -isnot [bool] -or !$ack.ok) { $script:bridge = $null }
    } catch { $script:bridge = $null } # No further sends or retries.
    finally { if ($response) { $response.Dispose() }; if ($content) { $content.Dispose() } }
}

# Business task: EAN-13 uses alternating weights 1,3 including the check digit.
$checked = $valid = 0
Get-Content -LiteralPath $InputFile | ForEach-Object {
    if ($_ -cmatch '^[0-9]{13}$') {
        $sum = 0
        for ($i = 0; $i -lt 13; $i++) { $sum += ([int][char]$_[$i] - 48) * (1 + 2 * ($i % 2)) }
        if ($sum % 10 -eq 0) { $valid++ }
    }
    $checked++
    if ($checked -eq 2) { Send-Progress $checked 'running' }
}
Send-Progress $checked 'succeeded'
if ($http) { $http.Dispose() }
"checked=$checked valid=$valid invalid=$($checked - $valid)"
