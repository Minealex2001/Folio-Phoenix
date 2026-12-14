param([string[]]$ExeArgs,[string]$EnvStr="",[string]$Exe,[string]$Data,[string]$Out,[string]$Seq,[int]$Wait=4)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int hh,bool r);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EP cb, IntPtr l);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 public delegate bool EP(IntPtr h, IntPtr l);
 public static System.Collections.Generic.List<IntPtr> ForPid(uint pid){ var r=new System.Collections.Generic.List<IntPtr>(); EnumWindows((h,l)=>{ uint p; GetWindowThreadProcessId(h,out p); if(p==pid && IsWindowVisible(h)) r.Add(h); return true;}, IntPtr.Zero); return r; }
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
function SnapH($hh2,$name) { $r = New-Object W+R; [W]::GetWindowRect($hh2,[ref]$r) | Out-Null
 $w=$r.Rt-$r.L; $hh=$r.B-$r.T; $bmp = New-Object System.Drawing.Bitmap $w,$hh
 $g=[System.Drawing.Graphics]::FromImage($bmp); $dc=$g.GetHdc(); [W]::PrintWindow($hh2,$dc,2) | Out-Null; $g.ReleaseHdc($dc); $g.Dispose()
 $bmp.Save("$Out\$name.png"); $bmp.Dispose() }
foreach ($s in $Seq.Split('|')) {
  if ($s -like 'pophold:*') { $xy=$s.Substring(8).Split(','); $list=[W]::ForPid([uint32]$p.Id); foreach($w2 in $list){ if($w2 -ne $h){ $l=[IntPtr](([int]$xy[1] -shl 16) -bor [int]$xy[0]); [W]::PostMessage($w2,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 200; [W]::PostMessage($w2,0x201,[IntPtr]1,$l)|Out-Null; Start-Sleep -Milliseconds 400; [W]::PostMessage($w2,0x202,[IntPtr]0,$l)|Out-Null; break } } }
  elseif ($s -eq 'inactive') { [W]::PostMessage($h,0x0006,[IntPtr]0,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 100 }
  elseif ($s -eq 'active') { [W]::PostMessage($h,0x0006,[IntPtr]1,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 100 }
  elseif ($s -like 'snappop:*') { $list=[W]::ForPid([uint32]$p.Id); "windows of my pid: " + ($list.Count) | Out-Host; foreach($w2 in $list){ if($w2 -ne $h){ SnapH $w2 $s.Substring(8); break } } }
  elseif ($s -like 'snap:*') { Snap $s.Substring(5) }
  elseif ($s -like 'wait:*') { Start-Sleep -Milliseconds ([int]$s.Substring(5)) }
  elseif ($s -eq 'enter') { [W]::PostMessage($h,0x100,[IntPtr]13,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'key:*') { [W]::PostMessage($h,0x100,[IntPtr][int]$s.Substring(4),[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 120 }
  elseif ($s -like 'hold:*') { $xy=$s.Substring(5).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 200; [W]::PostMessage($h,0x201,[IntPtr]1,$l)|Out-Null; Start-Sleep -Milliseconds 500; [W]::PostMessage($h,0x202,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'rhold:*') { $xy=$s.Substring(6).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 200; [W]::PostMessage($h,0x204,[IntPtr]2,$l)|Out-Null; Start-Sleep -Milliseconds 400; [W]::PostMessage($h,0x205,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 100 }
  elseif ($s -eq 'esc') { [W]::PostMessage($h,0x100,[IntPtr]27,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 80 }
  elseif ($s -like 'poptext:*') { $list=[W]::ForPid([uint32]$p.Id); foreach($w2 in $list){ if($w2 -ne $h){ foreach ($c in $s.Substring(8).ToCharArray()) { [W]::PostMessage($w2,0x102,[IntPtr][int]$c,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 25 }; break } } }
  elseif ($s -eq 'popenter') { $list=[W]::ForPid([uint32]$p.Id); foreach($w2 in $list){ if($w2 -ne $h){ [W]::PostMessage($w2,0x100,[IntPtr]13,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 80; break } } }
  elseif ($s -like 'text:*') { foreach ($c in $s.Substring(5).ToCharArray()) { [W]::PostMessage($h,0x102,[IntPtr][int]$c,[IntPtr]1)|Out-Null; Start-Sleep -Milliseconds 25 } }
  elseif ($s -eq 'min') { [W]::PostMessage($h,0x112,[IntPtr]0xF020,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 800 }
  elseif ($s -eq 'restore') { [W]::PostMessage($h,0x112,[IntPtr]0xF120,[IntPtr]0)|Out-Null; Start-Sleep -Milliseconds 800 }
  elseif ($s -like 'size:*') { $a=$s.Substring(5).Split(','); [W]::MoveWindow($h,0,0,[int]$a[0],[int]$a[1],$true)|Out-Null; Start-Sleep -Milliseconds 600 }
  elseif ($s -like 'scroll:*') { $a=$s.Substring(7).Split(','); $r = New-Object W+R; [W]::GetWindowRect($h,[ref]$r)|Out-Null; $sx=$r.L+[int]$a[0]; $sy=$r.T+[int]$a[1]; $l=[IntPtr](($sy -shl 16) -bor ($sx -band 0xFFFF)); $wp=[IntPtr](([int64]([int]$a[2]) -shl 16) -band 0xFFFFFFFF); $cl=[IntPtr]((([int]$a[1]-29) -shl 16) -bor [int]$a[0]); [W]::PostMessage($h,0x200,[IntPtr]0,$cl)|Out-Null; Start-Sleep -Milliseconds 80; [W]::PostMessage($h,0x20A,$wp,$l)|Out-Null; Start-Sleep -Milliseconds 300 }
  elseif ($s -like 'click:*') { $xy=$s.Substring(6).Split(','); $l=[IntPtr]((([int]$xy[1]-29) -shl 16) -bor ([int]$xy[0]-8)); [W]::PostMessage($h,0x200,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x201,[IntPtr]1,$l)|Out-Null; Start-Sleep -Milliseconds 60; [W]::PostMessage($h,0x202,[IntPtr]0,$l)|Out-Null; Start-Sleep -Milliseconds 80 }
}
$p.Kill()



