# Helpers for testing Folio's tray, single instance and window lifecycle. Dot-source it.
# Only windows of processes this script started are touched (found by PID); only PostMessage and
# PrintWindow are used on them. Never SendInput / SetForegroundWindow.
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class TW {
 public delegate bool EnumProc(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessage(string s);
 [DllImport("shell32.dll")] public static extern int Shell_NotifyIconGetRect(ref NII id, out R r);
 [DllImport("shell32.dll", CharSet=CharSet.Unicode)] public static extern bool Shell_NotifyIcon(uint m, ref NID d);
 public struct R { public int L,T,Rt,B; }
 [StructLayout(LayoutKind.Sequential)] public struct NII { public uint cbSize; public IntPtr hWnd; public uint uID; public Guid guid; }
 [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct NID { public uint cbSize; public IntPtr hWnd; public uint uID; public uint uFlags; public uint uCallbackMessage; public IntPtr hIcon;
   [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string szTip; public uint dwState; public uint dwStateMask;
   [MarshalAs(UnmanagedType.ByValTStr, SizeConst=256)] public string szInfo; public uint uVersion;
   [MarshalAs(UnmanagedType.ByValTStr, SizeConst=64)] public string szInfoTitle; public uint dwInfoFlags; public Guid guidItem; public IntPtr hBalloonIcon; }
 public static List<string> Of(uint pid) { var o = new List<string>();
  EnumWindows((h,l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) { var c = new StringBuilder(256); GetClassName(h,c,256); var t = new StringBuilder(256); GetWindowText(h,t,256);
    o.Add(h.ToInt64() + "|" + c + "|" + t + "|" + (IsWindowVisible(h)?1:0) + "|" + (IsIconic(h)?1:0)); } return true; }, IntPtr.Zero); return o; }
 public static bool IconExists(IntPtr h) { var id = new NII(); id.cbSize = (uint)Marshal.SizeOf(typeof(NII)); id.hWnd = h; id.uID = 1; R r; return Shell_NotifyIconGetRect(ref id, out r) == 0; }
 public static bool DeleteIcon(IntPtr h) { var d = new NID(); d.cbSize = (uint)Marshal.SizeOf(typeof(NID)); d.hWnd = h; d.uID = 1; d.szTip=""; d.szInfo=""; d.szInfoTitle=""; return Shell_NotifyIcon(2, ref d); }
}
"@
$global:FolioProcs = @()

function Start-Folio([string]$Exe, [string[]]$FolioArgs, [string]$ErrFile) {
  $p = Start-Process -FilePath $Exe -ArgumentList $FolioArgs -PassThru -RedirectStandardError $ErrFile
  $global:FolioProcs += $p
  return $p
}
# My process's windows: objects with Hwnd, Class, Title, Visible, Iconic.
function Get-Wins($p) {
  [TW]::Of([uint32]$p.Id) | % { $a = $_.Split('|'); [pscustomobject]@{ Hwnd=[IntPtr][int64]$a[0]; Class=$a[1]; Title=$a[2]; Visible=($a[3] -eq '1'); Iconic=($a[4] -eq '1') } }
}
function Get-Tray($p) { Get-Wins $p | ? { $_.Class -like 'Folio.Tray*' } | Select -First 1 }
# The main window: the gpui window titled like Folio's main window.
function Get-Main($p) { Get-Wins $p | ? { $_.Class -notlike 'Folio.Tray*' -and $_.Class -notlike '#32*' -and $_.Title -in @('Folio', 'Folio (dev)') } | Select -First 1 }
function Get-Popup($p) { Get-Wins $p | ? { $_.Class -notlike 'Folio.Tray*' -and $_.Class -notlike '#32*' -and $_.Title -notin @('Folio', 'Folio (dev)') -and $_.Visible } }
function Post($h, [uint32]$m, [int64]$w = 0, [int64]$l = 0) { [TW]::PostMessage($h, $m, [IntPtr]$w, [IntPtr]$l) | Out-Null }
$WM_TRAY = 0x8001; $WM_COMMAND = 0x111; $WM_CLOSE = 0x10; $WM_CANCELMODE = 0x1F; $NIN_SELECT = 0x400; $WM_CONTEXTMENU = 0x7B
function Snap($h, [string]$path) { $r = New-Object TW+R; [TW]::GetWindowRect($h, [ref]$r) | Out-Null
  $w = $r.Rt - $r.L; $hh = $r.B - $r.T; if ($w -le 0 -or $hh -le 0) { return }
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [TW]::PrintWindow($h, $dc, 2) | Out-Null; $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($path); $bmp.Dispose() }
function Stop-MyFolios { foreach ($p in $global:FolioProcs) { if (-not $p.HasExited) { $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue; if ($q -and $q.Path -like '*worktrees\tray*') { $q.Kill() } } } }
