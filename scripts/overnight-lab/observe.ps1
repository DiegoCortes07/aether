#Requires -Version 7.4
# Dot sourcing never starts a program. The operator owns the CLI and its stdin.
if (!(Get-Variable -Name OvernightLabObservers -Scope Script -ErrorAction SilentlyContinue)) {
    $script:OvernightLabObservers = [Collections.Generic.HashSet[Diagnostics.Process]]::new()
}

function Start-LabObserver {
    param([Parameter(Mandatory)][ValidateSet('gentle','claude','exec','codex','agy')][string]$Driver)
    $node = (Get-Command node -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    $info = [Diagnostics.ProcessStartInfo]::new($node)
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardInputEncoding = [Text.UTF8Encoding]::new($false, $true)
    $info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false, $true)
    $info.ArgumentList.Add((Join-Path $PSScriptRoot 'observe.mjs'))
    $info.ArgumentList.Add($Driver.ToLowerInvariant())
    $process = [Diagnostics.Process]::Start($info)
    $process.StandardInput.AutoFlush = $true
    $process.StandardInput.NewLine = "`n"
    $null = $script:OvernightLabObservers.Add($process)
    [pscustomobject]@{
        Process = $process
        ActiveAgent = $null
        Drain = $process.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        Closed = $false
        Failed = $false
        Permission = $false
        Blocked = $false
    }
}

function Add-LabRecord {
    param([Parameter(Mandatory)]$Watch, [Parameter(Mandatory)][hashtable]$Record)
    if ($Watch.Closed -or $Watch.Failed -or !$script:OvernightLabObservers.Contains($Watch.Process)) {
        throw 'Observador no disponible'
    }
    try {
        $limit = [TimeSpan]::FromSeconds(5)
        $line = ConvertTo-Json -InputObject $Record -Depth 3 -Compress -ErrorAction Stop
        $null = $Watch.Process.StandardInput.WriteLineAsync($line).WaitAsync($limit).GetAwaiter().GetResult()
        $raw = $Watch.Process.StandardOutput.ReadLineAsync().WaitAsync($limit).GetAwaiter().GetResult()
        if (!$raw) { throw 'EOF' }
        $summary = ConvertFrom-Json -InputObject $raw -AsHashtable -ErrorAction Stop
        if ($summary.abnormal) { $Watch.Failed = $true }
        return $summary
    } catch {
        $Watch.Failed = $true
        throw 'Observación interrumpida. Conserva el caso; no reenvíes la operación.'
    }
}

function Read-LabEvents {
    param(
        [Parameter(Mandatory)]$Watch,
        [Parameter(Mandatory)][Diagnostics.Process]$Agent,
        [scriptblock]$Until,
        [ref]$Last,
        [ValidateRange(1,180)][int]$Seconds = 30
    )
    if ($Watch.Failed -or $Watch.Closed -or !$script:OvernightLabObservers.Contains($Watch.Process) -or
        $script:OvernightLabObservers.Contains($Agent)) { throw 'Canal no disponible' }
    if ($PSBoundParameters.ContainsKey('Last')) { $Last.Value = $null }
    if ($null -eq $Watch.ActiveAgent) {
        $Watch.ActiveAgent = $Agent
    } elseif (![object]::ReferenceEquals($Watch.ActiveAgent, $Agent)) {
        throw 'El proceso no corresponde al canal activo.'
    }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        while ($true) {
            $remaining = $Seconds - $clock.Elapsed.TotalSeconds
            if ($remaining -le 0) { throw 'Timeout' }
            $limit = [TimeSpan]::FromSeconds([Math]::Min(30.0, $remaining))
            $line = $Agent.StandardOutput.ReadLineAsync().WaitAsync($limit).GetAwaiter().GetResult()
            if ($null -eq $line) {
                if (!$Agent.WaitForExit(10000)) { throw 'Missing exit' }
                $summary = Add-LabRecord $Watch @{exit=$Agent.ExitCode}
                $Watch.ActiveAgent = $null
                return $summary
            }
            $summary = Add-LabRecord $Watch @{incoming=$line}
            if ($summary.abnormal) { return $summary }
            $stop = ($summary.signals.permission -and !$Watch.Permission) -or
                    ($summary.signals.blocked -and !$Watch.Blocked)
            $Watch.Permission = $summary.signals.permission
            $Watch.Blocked = $summary.signals.blocked
            if ($Until -or $stop) {
                $record = ConvertFrom-Json -InputObject $line -AsHashtable -ErrorAction Stop
                if ($stop -or (& $Until $record $summary.signals)) {
                    # Opt-in ephemeral access to the matching response, never in the report.
                    if ($PSBoundParameters.ContainsKey('Last')) { $Last.Value = $record }
                    return $summary
                }
            }
        }
    } catch {
        # A timed-out read might still be in flight. Never read again on this channel.
        $Watch.Failed = $true
        throw 'No se pudo observar el flujo. Interrumpe y reconcilia sin repetir la petición.'
    }
}

function Stop-LabObserver {
    param([Parameter(Mandatory)]$Watch)
    if ($Watch.Closed) { throw 'Observador ya cerrado' }
    $process = $Watch.Process
    if (!$script:OvernightLabObservers.Remove($process)) { throw 'Observador ajeno' }
    $Watch.Closed = $true
    try {
        try {
            $process.StandardInput.Close()
            if (!$process.WaitForExit(5000)) { throw 'Timeout' }
        } catch {
            # Only the Node observer started here. Never terminate ActiveAgent or a process tree.
            if (!$process.HasExited) {
                try { $process.Kill() } catch { if (!$process.HasExited) { throw 'No se pudo detener el observador.' } }
            }
            if (!$process.WaitForExit(2000)) { throw 'No se confirmó la salida del observador.' }
            throw 'El observador no terminó normalmente. Captura incompleta.'
        }
        if ($Watch.Failed -and $process.ExitCode -eq 0) { return 2 }
        return $process.ExitCode
    } finally {
        $process.Dispose()
    }
}
