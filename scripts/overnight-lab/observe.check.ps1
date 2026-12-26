# External VM only: exercise the real pipes with synthetic JSON, no agent or network.
#Requires -Version 7.4
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/observe.ps1"

function Assert-Observed($Condition, $Reason) {
    if (!$Condition) { throw $Reason }
}

$node = (Get-Command node -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$start = [Diagnostics.ProcessStartInfo]::new($node)
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardInput = $true
$start.ArgumentList.Add('-e')
$start.ArgumentList.Add(@'
const emit = event => console.log(JSON.stringify(event));
process.stdin.once('data', () => {
  emit({type:'thread.started', thread_id:'synthetic-private'});
  emit({type:'turn.started'});
  emit({type:'item.completed', item:{type:'agent_message',text:'sample-private'}});
  emit({type:'turn.completed'});
});
'@)

$watch = Start-LabObserver exec
$fake = [Diagnostics.Process]::Start($start)
try {
    $line = & $node "$PSScriptRoot/drivers/frame.mjs" exec first luna11bb22cc
    if ($LASTEXITCODE) { throw 'Generator failed' }
    $fake.StandardInput.WriteLine($line)
    $fake.StandardInput.Close()
    $sent = Add-LabRecord $watch @{step='first';wire=$line}
    Assert-Observed ($sent.sent -eq 1 -and $sent.signals.pending) 'Lost outbound frame'

    $event = $null
    $identity = Read-LabEvents $watch $fake -Until { param($e) $e.type -eq 'thread.started' } -Last ([ref]$event)
    Assert-Observed ($event.thread_id -ceq 'synthetic-private' -and $identity.signals.identity) 'Wrong ID'
    Assert-Observed (!$identity.signals.first) 'Receipt counted as delivery'
    # A second, valid process must not be allowed to finish the first one's turn.
    $alternate = [Diagnostics.Process]::Start($start)
    try {
        $alternate.StandardInput.WriteLine($line)
        $alternate.StandardInput.Close()
        $rejected = $false
        try { $null = Read-LabEvents $watch $alternate }
        catch { $rejected = $_.Exception.Message -eq 'El proceso no corresponde al canal activo.' }
        Assert-Observed $rejected 'Agent substitution accepted'
        Assert-Observed ($alternate.WaitForExit(5000)) 'Synthetic process did not exit'
        Assert-Observed ($alternate.StandardOutput.ReadLine() -match 'thread.started') 'Wrong stream consumed'
    } finally { $alternate.Dispose() }
    $final = Read-LabEvents $watch $fake
    Assert-Observed ($final.received -eq 4 -and $final.signals.first) 'Lost terminal'
    Assert-Observed ($final.exits -eq 1 -and !$final.open -and !$final.abnormal) 'Missing exit'
    Assert-Observed ((@($sent,$identity,$final) | ConvertTo-Json -Depth 6) -notmatch 'private|luna') 'Unexpected payload'
    Assert-Observed ((Stop-LabObserver $watch) -eq 0) 'Unexpected observer exit'
} finally {
    if (!$watch.Closed) { $null = Stop-LabObserver $watch }
    $fake.Dispose()
}

$watch = Start-LabObserver gentle
try {
    $line = & $node "$PSScriptRoot/gentle/line.mjs" A1 get_state
    if ($LASTEXITCODE) { throw 'Gentle generator failed' }
    $pending = Add-LabRecord $watch @{step='get_state';wire=$line}
    Assert-Observed $pending.signals.pending 'Missing open request'
    Assert-Observed ((Stop-LabObserver $watch) -eq 2) 'Lost contact treated as clean'
} finally {
    if (!$watch.Closed) { $null = Stop-LabObserver $watch }
}
# Substitute only the observer program inside a fresh external test directory.
# It ignores EOF. The unrelated synthetic process must remain under operator control.
$dir = [IO.Directory]::CreateTempSubdirectory('aether-watch-').FullName
try {
    Copy-Item -LiteralPath "$PSScriptRoot/observe.ps1" -Destination $dir
    Set-Content -LiteralPath "$dir/observe.mjs" -Value 'setTimeout(() => process.exit(3), 15000);' -Encoding utf8NoBOM
    & {
        . "$dir/observe.ps1"
        $stalled = Start-LabObserver exec
        $external = [Diagnostics.Process]::GetProcessById($stalled.Process.Id)
        $null = $external.Handle
        $agent = [Diagnostics.Process]::Start($start)
        try {
            $notOwned = $false
            try { $null = Stop-LabObserver ([pscustomobject]@{Process=$agent;Closed=$false}) }
            catch { $notOwned = $_.Exception.Message -eq 'Observador ajeno' }
            Assert-Observed $notOwned 'Allowed disposal of an unowned process'
            $timedOut = $false
            try { $null = Stop-LabObserver $stalled }
            catch { $timedOut = $_.Exception.Message -like 'El observador no terminó*' }
            Assert-Observed $timedOut 'Stalled observer not reported'
            Assert-Observed ($external.WaitForExit(1000)) 'Observer survived cleanup'
            Assert-Observed (!$agent.HasExited) 'Unrelated process terminated'
        } finally {
            $agent.StandardInput.Close()
            $null = $agent.WaitForExit(5000)
            $agent.Dispose()
            $external.Dispose()
        }
    }
} finally {
    Remove-Item -LiteralPath "$dir/observe.ps1","$dir/observe.mjs" -ErrorAction SilentlyContinue
    [IO.Directory]::Delete($dir)
}
'OK: synthetic observation only'
