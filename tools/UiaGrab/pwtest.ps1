# 用 PrintWindow 直接抓窗口位图（不受遮挡影响）
param(
    [int]$ProcId = 0,
    [string]$OutFile = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab\printwindow-test.png'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Runtime.InteropServices;
public class PW2{
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr hdc,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int hh,bool r);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 [StructLayout(LayoutKind.Sequential)] public struct RECT{public int L,T,R,B;}
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 public static IntPtr Find(uint pid){
   IntPtr found=IntPtr.Zero;
   EnumWindows(delegate(IntPtr h,IntPtr l){
     uint q; GetWindowThreadProcessId(h,out q);
     if(q==pid && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r);
       if((r.R-r.L)>300){ found=h; return false; } }
     return true;},IntPtr.Zero);
   return found;}
 public static void Click(int x,int y){
   SetCursorPos(x,y); System.Threading.Thread.Sleep(100);
   mouse_event(0x0002,0,0,0,UIntPtr.Zero); mouse_event(0x0004,0,0,0,UIntPtr.Zero);}
}
'@

function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object PW2+RECT
    [PW2]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $hh = $r.B - $r.T
    if ($w -le 0 -or $hh -le 0) { return $false }
    $bmp = New-Object System.Drawing.Bitmap $w, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    $ok = [PW2]::PrintWindow($h, $hdc, 2)
    $g.ReleaseHdc($hdc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    return $ok
}

$h = [PW2]::Find([uint32]$ProcId)
if ($h -eq [IntPtr]::Zero) { '未找到可见窗口'; exit 2 }
$fg = [PW2]::GetForegroundWindow()
"目标窗口=$h 前景窗口=$fg 是否相同=$($fg -eq $h)"
[PW2]::ShowWindow($h, 9) | Out-Null
[PW2]::MoveWindow($h, 40, 20, 1600, 900, $true) | Out-Null
Start-Sleep -Milliseconds 1000
$ok = Shot $h $OutFile
"PrintWindow 返回=$ok  文件=$OutFile  大小=$((Get-Item $OutFile).Length)"
