param([string]$Txt,[string]$Out,[string]$Voice,[string]$Voice2="",[int]$Rate=0)
Add-Type -AssemblyName System.Speech
$s=New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.Rate=$Rate
$fmt=New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000,[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,[System.Speech.AudioFormat.AudioChannel]::Mono)
$s.SetOutputToWaveFile($Out,$fmt)
$lines=Get-Content -Encoding UTF8 $Txt
$i=0; $rng=New-Object System.Random 7
foreach($l in $lines){
  $v= if($Voice2 -and ($i % 2 -eq 1)){$Voice2}else{$Voice}
  $s.SelectVoice($v); $s.Speak($l)
  $pb=New-Object System.Speech.Synthesis.PromptBuilder
  $ms= if($i % 6 -eq 5){3000}else{600+$rng.Next(0,900)}
  $pb.AppendBreak([TimeSpan]::FromMilliseconds($ms)); $s.Speak($pb)
  $i++
}
$s.Dispose()
