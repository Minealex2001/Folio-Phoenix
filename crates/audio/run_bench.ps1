# Usage: .\run_bench.ps1 -Out results_cpu.jsonl -Models base,small,small-q5_1 [-Gpu] [-Quick]
param([string]$Out, [string[]]$Models, [switch]$Gpu, [switch]$Quick)
. "$PSScriptRoot\env.ps1"
$exe = "$PSScriptRoot\target\release\examples\bench.exe"; $td = "$PSScriptRoot\testdata"
$g = if ($Gpu) { @("--gpu") } else { @() }
function Run($model, $wav, $ref, $lang, $mode, $speed) {
  $m = "$env:FOLIO_MODELS\ggml-$model.bin"
  $line = & $exe --model $m --wav "$td\$wav" --ref "$td\$ref" --lang $lang --mode $mode --speed $speed @g 2>$null | Select-Object -Last 1
  if ($line) { $o = $line | ConvertFrom-Json; $o | Add-Member label $model; $o | Add-Member lang $lang; ($o | ConvertTo-Json -Compress) | Add-Content $Out; "{0} {1} {2} {3} wer={4} rtf={5}" -f $model,$wav,$mode,$speed,$o.wer,$o.rtf_wall }
}
foreach ($m in $Models) {
  Run $m es.wav es.txt es stream 1
  Run $m en.wav en.txt en stream 1
  Run $m jfk.wav jfk.txt en stream 1
  Run $m es.wav es.txt es fixed30 0
  Run $m es.wav es.txt es fixed10 0
  Run $m en.wav en.txt en fixed30 0
  Run $m en.wav en.txt en fixed10 0
  if (-not $Quick) {
    Run $m es_noisy.wav es.txt es stream 3
    Run $m en_noisy.wav en.txt en stream 3
    Run $m es_2voices.wav es.txt es stream 3
    Run $m es_noisy.wav es.txt es fixed30 0
    Run $m en_noisy.wav en.txt en fixed30 0
  }
}
