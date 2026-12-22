param([string[]]$ExeArgs,[string]$EnvStr="",[string]$Exe,[string]$Data,[string]$Out,[string]$Seq,[int]$Wait=4)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int hh,bool r);
 public struct R { public int L,T,Rt,B; } }
"@
$env:FOLIO_TEST_NO_CLIPBOARD="1"; $env:FOLIO_DEBUG_EXTERNAL="1"; $env:FOLIO_AUTO_NOTEBOOK="1"
# Safety: the app makes automatic backups into the user's real Documents folder by default. Unless the caller
# chose a folder, send them (and the test file association) to a throwaway place.
if(-not ($EnvStr -match "FOLIO_BACKUP_DIR=")){ $bk=Join-Path $env:TEMP ("folio-uitest-backups-"+$PID); New-Item -ItemType Directory -Force $bk | Out-Null; [Environment]::SetEnvironmentVariable("FOLIO_BACKUP_DIR",$bk) }
if(-not ($EnvStr -match "FOLIO_TEST_ASSOC_EXT=")){ [Environment]::SetEnvironmentVariable("FOLIO_TEST_ASSOC_EXT",".foliobackupuitest") }
foreach($kv in $EnvStr.Split(";")){ if($kv){ $a=$kv.Split("=",2); [Environment]::SetEnvironmentVariable($a[0],$a[1]) } }
$env:FOLIO_RECOVERY_PDF_PATH="$Out\recovery.pdf"
$p = Start-Process -FilePath $Exe -ArgumentList $ExeArgs -PassThru -RedirectStandardError "$Out\err.txt"
Start-Sleep -Seconds $Wait
$p.Refresh(); $h = $p.MainWindowHandle
function Snap($name) { $r = New-Object W+R; [W]::GetWindowRect($h,[ref]$r) | Out-Null
 $w=$r.Rt-$r.L; $hh=$r.B-$r.T; $bmp = New-Object System.Drawing.Bitmap $w,$hh
 $g=[System.Drawing.Graphics]::FromImage($bmp); $dc=$g.GetHdc(); [W]::PrintWindow($h,$dc,2) | Out-Null; $g.ReleaseHdc($dc); $g.Dispose()
 $bmp.Save("$Out\$name.png"); $bmp.Dispose() }
foreach ($s in $Seq.Split('|')) {
  if ($s -like 'snap:*') { Snap $s.Substring(5) }
  # feed:<file>: hand another copy's changes to the app (FOLIO_TEST_REMOTE), without waiting
  elseif ($s -like 'feed:*') { $f=$s.Substring(5); $n=[IO.Path]::GetFileName($f); Copy-Item $f "$env:FOLIO_TEST_REMOTE\$n.part"; Move-Item "$env:FOLIO_TEST_REMOTE\$n.part" "$env:FOLIO_TEST_REMOTE\$n" }
  elseif ($s -like 'wait:*') { Start-Sleep -Milliseconds ([int]$s.Substring(5)) }
  elseif ($s -eq 'enter') { [W]::PostMessage($h,0x100,[IntPtr]13,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'key:*') { [W]::PostMessage($h,0x100,[IntPtr][int]$s.Substring(4),[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 120 }
  elseif ($s -like 'hold:*') { $xy=$s.Substring(5).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 200; [W]::PostMessage($h,0x201,[IntPtr]1,$l)|Out-Null; Start-Sleep -Milliseconds 500; [W]::PostMessage($h,0x202,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'rhold:*') { $xy=$s.Substring(6).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 200; [W]::PostMessage($h,0x204,[IntPtr]2,$l)|Out-Null; Start-Sleep -Milliseconds 400; [W]::PostMessage($h,0x205,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 100 }
  elseif ($s -like 'move:*') { $xy=$s.Substring(5).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 120 }
  elseif ($s -like 'xback:*' -or $s -like 'xfwd:*') { $v=$s.Substring($s.IndexOf(':')+1).Split(','); $l=[IntPtr]((([int]$v[1]-29) -shl 16) -bor ([int]$v[0]-8)); $xb=if($s -like 'xback:*'){1}else{2}; [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x20B,[IntPtr]($xb -shl 16),$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x20C,[IntPtr]($xb -shl 16),$l)|Out-Null; Start-Sleep -Milliseconds 200 }
  elseif ($s -eq 'esc') { [W]::PostMessage($h,0x100,[IntPtr]27,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'text:*') { foreach ($c in $s.Substring(5).ToCharArray()) { [W]::PostMessage($h,0x102,[IntPtr][int]$c,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 25 } }
  elseif ($s -eq 'min') { [W]::PostMessage($h,0x112,[IntPtr]0xF020,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 800 }
  elseif ($s -eq 'restore') { [W]::PostMessage($h,0x112,[IntPtr]0xF120,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 800 }
  elseif ($s -like 'size:*') { $a=$s.Substring(5).Split(','); [W]::MoveWindow($h,0,0,[int]$a[0],[int]$a[1],$true)|Out-Null; Start-Sleep -Milliseconds 600 }
  elseif ($s -like 'scroll:*') { $a=$s.Substring(7).Split(','); $r = New-Object W+R; [W]::GetWindowRect($h,[ref]$r)|Out-Null; $sx=$r.L+[int]$a[0]; $sy=$r.T+[int]$a[1]; $l=[IntPtr](($sy -shl 16) -bor ($sx -band 0xFFFF)); $wp=[IntPtr](([int64]([int]$a[2]) -shl 16) -band 0xFFFFFFFF); $cl=[IntPtr]((([int]$a[1]-29) -shl 16) -bor [int]$a[0]); [W]::PostMessage($h,0x200,[IntPtr]0,$cl)|Out-Null; Start-Sleep -Milliseconds 80; [W]::PostMessage($h,0x20A,$wp,$l)|Out-Null; Start-Sleep -Milliseconds 300 }
  elseif ($s -like 'drag:*' -or $s -like 'dragsnap:*') { $isn=$s -like 'dragsnap:*'; $v=$s.Substring($s.IndexOf(':')+1).Split(','); $x1=[int]$v[0];$y1=[int]$v[1];$x2=[int]$v[2];$y2=[int]$v[3]
    function L($x,$y){ [IntPtr]((($y-29) -shl 16) -bor (($x-8) -band 0xFFFF)) }
    [W]::PostMessage($h,0x200,[IntPtr]0,(L $x1 $y1))|Out-Null; Start-Sleep -Milliseconds 150
    [W]::PostMessage($h,0x201,[IntPtr]1,(L $x1 $y1))|Out-Null; Start-Sleep -Milliseconds 120
    $n=18; for($i=1;$i -le $n;$i++){ $x=[int]($x1+($x2-$x1)*$i/$n); $y=[int]($y1+($y2-$y1)*$i/$n); [W]::PostMessage($h,0x200,[IntPtr]1,(L $x $y))|Out-Null; Start-Sleep -Milliseconds 35 }
    Start-Sleep -Milliseconds 500
    if($isn){ Snap $v[4]; Start-Sleep -Milliseconds 100 }
    [W]::PostMessage($h,0x202,[IntPtr]0,(L $x2 $y2))|Out-Null; Start-Sleep -Milliseconds 700 }
  elseif ($s -like 'dragesc:*') { $v=$s.Substring(8).Split(','); $x1=[int]$v[0];$y1=[int]$v[1];$x2=[int]$v[2];$y2=[int]$v[3]
    function L($x,$y){ [IntPtr]((($y-29) -shl 16) -bor (($x-8) -band 0xFFFF)) }
    [W]::PostMessage($h,0x200,[IntPtr]0,(L $x1 $y1))|Out-Null; Start-Sleep -Milliseconds 150
    [W]::PostMessage($h,0x201,[IntPtr]1,(L $x1 $y1))|Out-Null; Start-Sleep -Milliseconds 120
    $n=12; for($i=1;$i -le $n;$i++){ $x=[int]($x1+($x2-$x1)*$i/$n); $y=[int]($y1+($y2-$y1)*$i/$n); [W]::PostMessage($h,0x200,[IntPtr]1,(L $x $y))|Out-Null; Start-Sleep -Milliseconds 35 }
    Start-Sleep -Milliseconds 300
    [W]::PostMessage($h,0x100,[IntPtr]27,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 300
    [W]::PostMessage($h,0x202,[IntPtr]0,(L $x2 $y2))|Out-Null; Start-Sleep -Milliseconds 500 }
  elseif ($s -like 'click:*') { $xy=$s.Substring(6).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x201,[IntPtr]1,$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x202,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 80 }
}
$p.Kill()



