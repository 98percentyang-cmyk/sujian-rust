# 滚动 + 截图：抓取长页面全部内容
param(
    [int]$ProcId = 21168,
    [string]$Tag = 'scroll',
    [int]$Steps = 6,
    [int]$Delta = -600,
    [int]$ScrollX = 800,
    [int]$ScrollY = 500,
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Runtime.InteropServices;
public class W5{
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr hdc,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int hh,uint f);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,int dx,int dy,uint d,UIntPtr e);
 [StructLayout(LayoutKind.Sequential)] public struct RECT{public int L,T,R,B;}
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 public static IntPtr Find(uint pid){
   IntPtr found=IntPtr.Zero;
   EnumWindows(delegate(IntPtr h,IntPtr l){
     uint q; GetWindowThreadProcessId(h,out q);
     if(q==pid && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r);
       if((r.R-r.L)>400){ found=h; return false; } }
     return true;},IntPtr.Zero);
   return found;}
 public static IntPtr FindTitle(uint pid,string title){
   IntPtr found=IntPtr.Zero;
   EnumWindows(delegate(IntPtr h,IntPtr l){
     uint q; GetWindowThreadProcessId(h,out q);
     if(q==pid && IsWindowVisible(h)){
       int n=GetWindowTextLength(h); var sb=new System.Text.StringBuilder(n+2);
       GetWindowText(h,sb,sb.Capacity);
       if(sb.ToString().Contains(title)){ found=h; return false; } }
     return true;},IntPtr.Zero);
   return found;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetWindowText(IntPtr h,System.Text.StringBuilder s,int c);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetWindowTextLength(IntPtr h);
 public static string Title(IntPtr h){
   int n=GetWindowTextLength(h); var sb=new System.Text.StringBuilder(n+2); GetWindowText(h,sb,sb.Capacity); return sb.ToString();}
 public static void Wheel(int x,int y,int delta){
   SetCursorPos(x,y); System.Threading.Thread.Sleep(120);
   mouse_event(0x0800,0,0,(uint)delta,UIntPtr.Zero);}
 public static bool Top(IntPtr h,int x,int y,int w,int hh){ return SetWindowPos(h,new IntPtr(-1),x,y,w,hh,0x0040);}
 public static bool Untop(IntPtr h){ return SetWindowPos(h,new IntPtr(-2),0,0,0,0,0x0003);}
}
'@
function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object W5+RECT
    [W5]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $hh = $r.B - $r.T
    if ($w -le 0 -or $hh -le 0) { return }
    $bmp = New-Object System.Drawing.Bitmap $w, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [W5]::PrintWindow($h, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
$h = [W5]::Find([uint32]$ProcId)
if ($h -eq [IntPtr]::Zero) { '未找到窗口'; exit 2 }
"窗口标题: $([W5]::Title($h))"
[W5]::Top($h, 60, 30, 1600, 900) | Out-Null
Start-Sleep -Milliseconds 900
$r = New-Object W5+RECT
[W5]::GetWindowRect($h, [ref]$r) | Out-Null
$ax = [int](($r.L + $r.R) / 2); $ay = [int](($r.T + $r.B) / 2)
Shot $h (Join-Path $OutDir "$Tag`_00.png")
for ($i = 1; $i -le $Steps; $i++) {
    [W5]::Wheel($ax, $ay, $Delta)
    Start-Sleep -Milliseconds 900
    Shot $h (Join-Path $OutDir ("{0}_{1:d2}.png" -f $Tag, $i))
    "已截 $Tag $_"
}
[W5]::Untop($h) | Out-Null
'完成'
