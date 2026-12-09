param([string]$Exe, [string]$Out, [switch]$Gpu, [string[]]$Runs)
# each run: model|wav|ref|lang|speed|threads
. "$PSScriptRoot\env.ps1"; $td = "$PSScriptRoot\testdata"
foreach ($r in $Runs) {
  $m,$wav,$ref,$lang,$speed,$thr = $r.Split('|')
  $a = @("--model","$env:FOLIO_MODELS\ggml-$m.bin","--wav","$td\$wav","--ref","$td\$ref","--lang",$lang,"--mode","stream","--speed",$speed)
  if ($Gpu) { $a += "--gpu" }; if ($thr) { $a += @("--threads",$thr) }
  $line = & $Exe @a 2>$null | Select-Object -Last 1
  if ($line) { $o = $line | ConvertFrom-Json; $o | Add-Member label $m; $o | Add-Member lang $lang; $o | Add-Member threads_arg $thr; ($o | ConvertTo-Json -Compress) | Add-Content $Out
    "{0} {1} gpu={2} wer={3} rtf={4} lat50={5} tickmax={6}/{7}" -f $m,$wav,$Gpu.IsPresent,$o.wer,$o.rtf_wall,$o.lat_p50_ms,$o.tick_max_late_ms,$o.tick_idle_max_late_ms }
}
