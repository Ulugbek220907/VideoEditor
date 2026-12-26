# Reads a text aloud into a sound file with the voices Windows has. Without
# a file it lists them: name, language and that language's name.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
Add-Type -AssemblyName System.Speech
$reader = New-Object System.Speech.Synthesis.SpeechSynthesizer
if (-not $env:SPEAK_FILE) {
    foreach ($voice in $reader.GetInstalledVoices()) {
        $about = $voice.VoiceInfo
        if ($voice.Enabled) { "$($about.Name)`t$($about.Culture.Name)`t$($about.Culture.NativeName)" }
    }
    exit
}
if ($env:SPEAK_VOICE) { $reader.SelectVoice($env:SPEAK_VOICE) }
$reader.Rate = [int]$env:SPEAK_RATE
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(44100, 'Sixteen', 'Mono')
$reader.SetOutputToWaveFile($env:SPEAK_FILE, $format)
$reader.Speak($env:SPEAK_TEXT)
$reader.Dispose()
