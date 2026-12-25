# The Windows speech host of the Aether voice (src-tauri/src/voice/host.rs runs it; protocol D2 in odd/tasks/voz-windows.md).
# Windows PowerShell 5.1 (powershell.exe) because it ships System.Speech, the offline recognizer and voices of Windows.
# UTF-8 JSON lines: one command per stdin line, one event per stdout line. Audio only ever lives in memory (base64 over
# the pipe); the microphone stays closed until the first listen. When stdin ends the host exits, so it dies with Aether.
# Keep this file ASCII: it travels in an environment variable and PowerShell 5.1 guesses the encoding of a script.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Speech
Add-Type -AssemblyName System.Web.Extensions

$utf8 = New-Object System.Text.UTF8Encoding($false)
$stdin = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), $utf8)
$stdout = New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(), $utf8)
$stdout.NewLine = "`n"
$json = New-Object System.Web.Script.Serialization.JavaScriptSerializer
$json.MaxJsonLength = [int]::MaxValue

# ---- output -------------------------------------------------------------------------------------------------------

function Emit($ev, $fields) {
    $obj = [ordered]@{ ev = $ev }
    if ($fields) { foreach ($k in $fields.Keys) { $obj[$k] = $fields[$k] } }
    $stdout.WriteLine($json.Serialize($obj))
    $stdout.Flush()
}

function Emit-Error($kind, $message) {
    try { Emit 'error' ([ordered]@{ kind = $kind; message = [string]$message }) } catch { }
}

function Opt($table, $key, $default) {
    if ($table.ContainsKey($key) -and $null -ne $table[$key]) { return $table[$key] }
    return $default
}

# ---- what is on this machine --------------------------------------------------------------------------------------

function Get-RecognizerInfos { return @([System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()) }

function Get-Microphones {
    try {
        $keys = Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture' -ErrorAction Stop
        return @($keys | Where-Object { (Get-ItemProperty $_.PSPath -Name DeviceState -ErrorAction SilentlyContinue).DeviceState -eq 1 }).Count
    } catch { return 0 }
}

# Windows' microphone privacy switch for desktop apps: Deny if any level denies, Allow if one allows, '' if unknown.
function Get-Consent {
    $values = @()
    foreach ($hive in 'HKCU', 'HKLM') {
        foreach ($sub in '', '\NonPackaged') {
            $path = $hive + ':\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone' + $sub
            try { $values += [string](Get-ItemProperty $path -Name Value -ErrorAction Stop).Value } catch { }
        }
    }
    if ($values -contains 'Deny') { return 'Deny' }
    if ($values -contains 'Allow') { return 'Allow' }
    return ''
}

# ---- recognition --------------------------------------------------------------------------------------------------

$script:rec = $null        # one engine for the whole run, created at the first listen
$script:dict = $null       # the dictation grammar, loaded once and toggled
$script:words = $null      # the keyword grammar of the recognition running, if any
$script:input = 'none'     # none | mic | wav: what the engine reads
$script:cur = $null        # the recognition running: kind, capture, phrases, purpose, minc, got, stopping, cancelled
$script:next = $null       # a listen/keywords/attend that waits for the running one to complete
$script:cancelAt = $null

function Get-Recognizer {
    if ($script:rec) { return $script:rec }
    $infos = Get-RecognizerInfos
    if ($infos.Count -eq 0) { Emit-Error 'no_recognizer' 'No hay reconocimiento de voz instalado en Windows.'; return $null }
    $info = $infos | Where-Object { $_.Culture.Name -like 'es-*' } | Select-Object -First 1
    if (-not $info) { $info = $infos[0] }
    try {
        $engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine($info)
        $script:dict = New-Object System.Speech.Recognition.DictationGrammar
        $engine.LoadGrammar($script:dict)
    } catch { Emit-Error 'recognizer' $_.Exception.Message; return $null }
    $script:rec = $engine
    $script:culture = $info.Culture
    foreach ($name in 'SpeechRecognized', 'SpeechRecognitionRejected', 'RecognizeCompleted') {
        [void](Register-ObjectEvent -InputObject $engine -EventName $name -SourceIdentifier ('rec.' + $name))
    }
    return $engine
}

function Start-Recognition($c) {
    $path = Opt $c 'input_wav' $null
    if (-not $path) {
        if ((Get-Consent) -eq 'Deny') { Emit-Error 'permission' 'Windows no deja que las aplicaciones de escritorio usen el microfono.'; return }
        if ((Get-Microphones) -eq 0) { Emit-Error 'no_device' 'No hay ningun microfono activo.'; return }
    }
    $rec = Get-Recognizer
    if (-not $rec) { return }
    try {
        if ($path) { $rec.SetInputToWaveFile([string]$path); $script:input = 'wav' }
        elseif ($script:input -ne 'mic') { $rec.SetInputToDefaultAudioDevice(); $script:input = 'mic' }
    } catch {
        $script:input = 'none'
        Emit-Error 'no_device' $_.Exception.Message
        return
    }
    $kind = [string]$c['cmd']
    $phrases = @(Opt $c 'phrases' @())
    try {
        if ($script:words) { $rec.UnloadGrammar($script:words); $script:words = $null }
        $cur = @{ kind = $kind; capture = [bool](Opt $c 'capture' $false); got = $false; stopping = $false; cancelled = $false
                  phrases = $phrases; purpose = [string](Opt $c 'purpose' 'wake'); minc = [double](Opt $c 'min_confidence' 0.6) }
        if ($kind -ne 'listen') {
            $choices = New-Object System.Speech.Recognition.Choices
            foreach ($p in $phrases) { $choices.Add([string]$p) }
            $builder = New-Object System.Speech.Recognition.GrammarBuilder
            $builder.Culture = $script:culture
            [void]$builder.Append($choices)
            $script:words = New-Object System.Speech.Recognition.Grammar($builder)
            $rec.LoadGrammar($script:words)
        }
        # 'attend' takes dictation with the keyword grammar loaded beside it.
        $script:dict.Enabled = ($kind -ne 'keywords')
        # The engine keeps its timeouts from one recognition to the next, so every one sets them all. Zero: no limit.
        $end = [double](Opt $c 'end_ms' 900)
        $rec.EndSilenceTimeout = [TimeSpan]::FromMilliseconds($end)
        $rec.EndSilenceTimeoutAmbiguous = [TimeSpan]::FromMilliseconds([double](Opt $c 'ambiguous_ms' $end))
        $rec.InitialSilenceTimeout = [TimeSpan]::FromMilliseconds([double](Opt $c 'initial_ms' 0))
        $rec.BabbleTimeout = [TimeSpan]::Zero
        $script:cur = $cur
        if ($kind -eq 'listen') {
            $rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Single)
        } else {
            $rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
        }
        if ($kind -ne 'keywords') { Emit 'listening' $null }
    } catch {
        $script:cur = $null
        Emit-Error 'recognizer' $_.Exception.Message
    }
}

# Ask for a recognition; if one is running it is cancelled silently and this one starts when it completes.
function Request-Recognition($c) {
    if ($script:cur) {
        $script:next = $c
        Stop-Recognition
    } else {
        Start-Recognition $c
    }
}

function Stop-Recognition {
    if ($script:cur -and -not $script:cur.cancelled) {
        $script:cur.cancelled = $true
        $script:cancelAt = Get-Date
        try { $script:rec.RecognizeAsyncCancel() } catch { }
    }
}

function Complete-Recognition {
    $script:cur = $null
    $script:cancelAt = $null
    if ($script:next) {
        $c = $script:next
        $script:next = $null
        Start-Recognition $c
    }
}

function Get-AudioBase64($result) {
    if ($null -eq $result -or $null -eq $result.Audio) { return $null }
    $ms = New-Object System.IO.MemoryStream
    try {
        $result.Audio.WriteToWaveStream($ms)
        return [Convert]::ToBase64String($ms.ToArray())
    } finally { $ms.Dispose() }
}

function On-Recognized($e, $rejected) {
    $cur = $script:cur
    if (-not $cur -or $cur.cancelled) { return }
    $result = $e.Result
    # While attending, dictation may win a keyword over the keyword grammar: its text says it as well. One heard badly
    # goes on as a phrase, so that a better engine decides.
    $word = $cur.kind -eq 'keywords' -or ($cur.kind -eq 'attend' -and ($result.Grammar -eq $script:words -or $cur.phrases -contains $result.Text))
    if ($word -and -not $rejected -and $result.Confidence -ge $cur.minc) {
        Emit 'keyword' ([ordered]@{ phrase = [string]$result.Text; purpose = $cur.purpose })
        return
    }
    if ($cur.kind -eq 'keywords') { return }
    $cur.got = $true
    if ($cur.capture) {
        $wav = Get-AudioBase64 $result
        if ($wav) { Emit 'audio' ([ordered]@{ wav = $wav }) } else { Emit 'unclear' $null }
    } elseif ($rejected -or [string]::IsNullOrWhiteSpace($result.Text)) {
        Emit 'unclear' $null
    } else {
        Emit 'heard' ([ordered]@{ text = [string]$result.Text; confidence = [double]$result.Confidence })
    }
}

function On-Completed($e) {
    $cur = $script:cur
    if ($cur -and -not $cur.cancelled) {
        if ($e.Error) {
            Emit-Error 'recognizer' $e.Error.Message
        } elseif ($cur.kind -eq 'listen' -and -not $cur.got) {
            if ($cur.stopping) { Emit 'stopped' $null } else { Emit 'silence' $null }
        } elseif ($cur.kind -eq 'attend') {
            Emit 'stopped' $null
        }
    }
    Complete-Recognition
}

# ---- synthesis and playback ---------------------------------------------------------------------------------------

$script:synth = $null
$script:spoken = 0         # prompts handed to the synthesizer that have not completed
$script:spokeCancelled = $false
$script:queue = New-Object System.Collections.Generic.Queue[object]
$script:player = $null
$script:playEnd = $null
$script:playing = $false

function Get-Synth {
    if ($script:synth) { return $script:synth }
    $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
    foreach ($name in 'SpeakStarted', 'SpeakCompleted') {
        [void](Register-ObjectEvent -InputObject $s -EventName $name -SourceIdentifier ('syn.' + $name))
    }
    $script:synth = $s
    return $s
}

function Invoke-Speak($c) {
    $s = Get-Synth
    $voices = @($s.GetInstalledVoices() | Where-Object { $_.Enabled })
    $wanted = Opt $c 'voice' $null
    $voice = $null
    if ($wanted) { $voice = $voices | Where-Object { $_.VoiceInfo.Name -eq $wanted } | Select-Object -First 1 }
    if (-not $voice) { $voice = $voices | Where-Object { $_.VoiceInfo.Culture.Name -like 'es-*' } | Select-Object -First 1 }
    if (-not $voice -and $voices.Count -gt 0) { $voice = $voices[0] }
    if (-not $voice) { Emit-Error 'synthesizer' 'No hay voces instaladas en Windows.'; return }
    try {
        $s.SelectVoice($voice.VoiceInfo.Name)
        $s.SetOutputToDefaultAudioDevice()
    } catch { Emit-Error 'no_device' $_.Exception.Message; return }
    try {
        [void]$s.SpeakAsync([string]$c['text'])
        $script:spoken++
    } catch { Emit-Error 'synthesizer' $_.Exception.Message }
}

function Get-WavMs([byte[]]$bytes) {
    $pos = 12
    $rate = 0
    while ($pos + 8 -le $bytes.Length) {
        $id = [Text.Encoding]::ASCII.GetString($bytes, $pos, 4)
        $size = [BitConverter]::ToUInt32($bytes, $pos + 4)
        if ($id -eq 'fmt ') { $rate = [BitConverter]::ToUInt32($bytes, $pos + 16) }
        if ($id -eq 'data') {
            if ($rate -le 0) { break }
            $size = [Math]::Min([double]$size, [double]($bytes.Length - $pos - 8))
            return [int][Math]::Ceiling($size * 1000.0 / $rate)
        }
        $pos += 8 + $size + ($size % 2)
    }
    throw 'WAV no valido'
}

function Start-NextClip {
    while ($script:queue.Count -gt 0) {
        $clip = $script:queue.Dequeue()
        try {
            $ms = New-Object System.IO.MemoryStream(, $clip.bytes)
            $p = New-Object System.Media.SoundPlayer($ms)
            $p.Play()
            $script:player = $p
            $script:playEnd = (Get-Date).AddMilliseconds($clip.ms + 120)
            if (-not $script:playing) { $script:playing = $true; Emit 'speaking' $null }
            return
        } catch { Emit-Error 'synthesizer' $_.Exception.Message }
    }
    if ($script:playing) {
        $script:playing = $false
        $script:player = $null
        $script:playEnd = $null
        Emit 'spoke' ([ordered]@{ cancelled = $false })
    }
}

function Stop-Playback {
    $was = $script:playing
    $script:queue.Clear()
    if ($script:player) { try { $script:player.Stop(); $script:player.Dispose() } catch { } }
    $script:player = $null
    $script:playEnd = $null
    $script:playing = $false
    return $was
}

function Stop-Speaking {
    if ($script:spoken -gt 0) {
        $script:spokeCancelled = $true
        $script:synth.SpeakAsyncCancelAll()
    }
    if (Stop-Playback) { Emit 'spoke' ([ordered]@{ cancelled = $true }) }
}

# ---- commands -----------------------------------------------------------------------------------------------------

function Handle-Command($line) {
    $c = $json.DeserializeObject($line)
    switch ([string]$c['cmd']) {
        'listen' { Request-Recognition $c }
        'keywords' { Request-Recognition $c }
        'attend' { Request-Recognition $c }
        'stop_listen' {
            if ($script:cur -and $script:cur.kind -ne 'keywords' -and -not $script:cur.cancelled) {
                $script:cur.stopping = $true
                try { $script:rec.RecognizeAsyncStop() } catch { Emit-Error 'recognizer' $_.Exception.Message }
            } else { Emit 'stopped' $null }
        }
        'cancel_listen' { $script:next = $null; Stop-Recognition }
        'speak' { Invoke-Speak $c }
        'play' {
            $bytes = [Convert]::FromBase64String([string]$c['wav'])
            $script:queue.Enqueue(@{ bytes = $bytes; ms = (Get-WavMs $bytes) })
            if (-not $script:player) { Start-NextClip }
        }
        'stop_speaking' { Stop-Speaking }
        'beep' { [System.Media.SystemSounds]::Asterisk.Play() }
        'quit' { $script:quit = $true }
        default { }
    }
}

function Handle-Event($ev) {
    $e = $ev.SourceEventArgs
    switch ($ev.SourceIdentifier) {
        'rec.SpeechRecognized' { On-Recognized $e $false }
        'rec.SpeechRecognitionRejected' { On-Recognized $e $true }
        'rec.RecognizeCompleted' { On-Completed $e }
        'syn.SpeakStarted' { Emit 'speaking' $null }
        'syn.SpeakCompleted' {
            if ($script:spoken -gt 0) { $script:spoken-- }
            if ($e.Cancelled) { $script:spokeCancelled = $true }
            if ($script:spoken -eq 0) {
                Emit 'spoke' ([ordered]@{ cancelled = $script:spokeCancelled })
                $script:spokeCancelled = $false
            }
        }
    }
}

# ---- main loop ----------------------------------------------------------------------------------------------------

$voices = @()
try {
    $synthProbe = New-Object System.Speech.Synthesis.SpeechSynthesizer
    foreach ($v in $synthProbe.GetInstalledVoices()) {
        if ($v.Enabled) { $voices += , ([object[]]@($v.VoiceInfo.Name, $v.VoiceInfo.Culture.Name)) }
    }
    $synthProbe.Dispose()
} catch { }
Emit 'ready' ([ordered]@{
    recognizers = [object[]]@(Get-RecognizerInfos | ForEach-Object { $_.Culture.Name })
    voices = [object[]]$voices
    microphones = [int](Get-Microphones)
    consent = (Get-Consent)
})

$line = $stdin.ReadLineAsync()
$script:quit = $false
while (-not $script:quit) {
    try {
        if ($line.IsCompleted) {
            if ($line.IsFaulted) { break }
            $text = $line.Result
            if ($null -eq $text) { break }
            $line = $stdin.ReadLineAsync()
            if ($text.Trim().Length -gt 0) {
                try { Handle-Command $text | Out-Null } catch { Emit-Error 'host' $_.Exception.Message }
            }
        }
        foreach ($ev in @(Get-Event -ErrorAction SilentlyContinue)) {
            Remove-Event -EventIdentifier $ev.EventIdentifier -ErrorAction SilentlyContinue
            try { Handle-Event $ev } catch { Emit-Error 'host' $_.Exception.Message }
        }
        if ($script:playEnd -and (Get-Date) -ge $script:playEnd) {
            try { $script:player.Dispose() } catch { }
            $script:player = $null
            $script:playEnd = $null
            Start-NextClip
        }
        # A cancelled recognition normally completes at once; do not wait forever for a stuck one.
        if ($script:cancelAt -and ((Get-Date) - $script:cancelAt).TotalSeconds -gt 3) { Complete-Recognition }
    } catch { Emit-Error 'host' $_.Exception.Message }
    Start-Sleep -Milliseconds 15
}

try { if ($script:rec) { $script:rec.RecognizeAsyncCancel() } } catch { }
try { if ($script:synth) { $script:synth.SpeakAsyncCancelAll() } } catch { }
[void](Stop-Playback)
