# Synthetic dictation-style sentences via Windows SAPI (System.Speech). Clearly synthetic:
# useful for names, numbers and formatting words, not a measure of real-speech accuracy.
param([string]$Out)
Add-Type -AssemblyName System.Speech
New-Item -ItemType Directory -Force $Out | Out-Null
$sentences = @(
  'Hi Priya, can we move the design review to Thursday at three thirty?',
  'Please send the invoice for twelve hundred dollars to Marcus by Friday.',
  'The meeting with the Lagos team starts at nine fifteen tomorrow morning.',
  'Remind me to call Doctor Okafor about the test results next week.',
  'I think we should ship version two before the end of the quarter.',
  'Add milk, eggs, and two loaves of bread to the shopping list.',
  'Our revenue grew by eighteen percent compared with last year.',
  'Can you check whether the GitHub build passed on the main branch?',
  'Thanks for your help yesterday, it really made a difference.',
  'The flight from London to Toronto leaves at seven in the evening.'
)
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$items = @()
for ($i = 0; $i -lt $sentences.Count; $i++) {
  $path = Join-Path $Out ("tts{0:d2}.wav" -f $i)
  $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $s.SetOutputToWaveFile($path, $fmt); $s.Speak($sentences[$i]); $s.Dispose()
  $bytes = (Get-Item $path).Length
  $items += [pscustomobject]@{ id = ("tts{0:d2}" -f $i); set = 'tts'; wav = $path; ref = $sentences[$i]; seconds = [math]::Round(($bytes - 44) / 32000.0, 3) }
}
$items | ConvertTo-Json | Out-File -Encoding utf8 (Join-Path $Out 'tts.json')
"voice: " + (New-Object System.Speech.Synthesis.SpeechSynthesizer).Voice.Name
