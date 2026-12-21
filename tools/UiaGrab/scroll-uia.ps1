# 用 UIA ScrollPattern 精确滚动窗口内容 + 截图
param(
    [int]$ProcId = 21168,
    [string]$Title = '速剪AI智能剪辑软件',
    [string]$ClickName = '',
    [string]$Tag = 'sp',
    [int]$Shots = 4,
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Collections.Generic;using System.Runtime.InteropServices;using System.Text;
public class W7{
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr hdc,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int hh,uint f);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern int GetWindowText(IntPtr h,StringBuilder s,int c);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);
 [StructLayout(LayoutKind.Sequential)] public struct RECT{public int L,T,R,B;}
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 public static string TitleOf(IntPtr h){var sb=new StringBuilder(512);GetWindowText(h,sb,512);return sb.ToString();}
 public static List<IntPtr> List(uint pid){
   var res=new List<IntPtr>();
   EnumWindows(delegate(IntPtr h,IntPtr l){
     uint q; GetWindowThreadProcessId(h,out q);
     if(q==pid && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r);
       if((r.R-r.L)>80 && (r.B-r.T)>80) res.Add(h); }
     return true;},IntPtr.Zero);
   return res;}
 public static void Click(int x,int y){
   SetCursorPos(x,y); System.Threading.Thread.Sleep(120);
   mouse_event(0x0002,0,0,0,UIntPtr.Zero); System.Threading.Thread.Sleep(40);
   mouse_event(0x0004,0,0,0,UIntPtr.Zero);}
 public static bool Top(IntPtr h,int x,int y,int w,int hh){ return SetWindowPos(h,new IntPtr(-1),x,y,w,hh,0x0040);}
 public static bool Untop(IntPtr h){ return SetWindowPos(h,new IntPtr(-2),0,0,0,0,0x0003);}
}
'@
function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object W7+RECT
    [W7]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $hh = $r.B - $r.T
    if ($w -le 0 -or $hh -le 0) { return }
    $bmp = New-Object System.Drawing.Bitmap $w, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [W7]::PrintWindow($h, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
$hs = [W7]::List([uint32]$ProcId)
$h = [IntPtr]::Zero
foreach ($x in $hs) { if ([W7]::TitleOf($x) -like "*$Title*") { $h = $x; break } }
if ($h -eq [IntPtr]::Zero) { '未找到窗口'; exit 2 }
[W7]::ShowWindow($h, 9) | Out-Null
[W7]::Top($h, 60, 30, 1600, 900) | Out-Null
Start-Sleep -Milliseconds 900

$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcId)
$ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$win = $null
foreach ($w in $ws) { if ($w.Current.NativeWindowHandle -eq $h.ToInt32()) { $win = $w; break } }
if (-not $win) { 'UIA 窗口未匹配'; exit 3 }

if ($ClickName) {
    $tc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $ClickName)
    $el = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $tc)
    if ($el) {
        $r = $el.Current.BoundingRectangle
        [W7]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
        "已点击 $ClickName"
        Start-Sleep -Milliseconds 2000
    } else { "未找到 $ClickName" }
}

# 找可滚动元素
$spc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::IsScrollPatternAvailableProperty, $true)
$scrollers = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $spc)
"可滚动元素数: $($scrollers.Count)"
$best = $null; $bestArea = 0
foreach ($s in $scrollers) {
    try {
        $sp = $s.GetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern)
        if ($sp.Current.VerticallyScrollable) {
            $r = $s.Current.BoundingRectangle
            $area = [double]$r.Width * [double]$r.Height
            if ($area -gt $bestArea) { $bestArea = $area; $best = $s }
        }
    } catch { }
}
Shot $h (Join-Path $OutDir "$Tag`_00.png")
if ($best) {
    "使用滚动容器 面积=$([int]$bestArea)"
    $sp = $best.GetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern)
    for ($i = 1; $i -le $Shots; $i++) {
        $pct = [Math]::Min(100, ($i * 100.0 / $Shots))
        try { $sp.SetScrollPercent([System.Windows.Automation.ScrollPattern]::NoScroll, $pct) } catch { "滚动失败 $($_.Exception.Message)" }
        Start-Sleep -Milliseconds 800
        Shot $h (Join-Path $OutDir ("{0}_{1:d2}.png" -f $Tag, $i))
    }
    "已截 $($Shots + 1) 张"
} else {
    '没有可滚动容器（单屏页面）'
}
[W7]::Untop($h) | Out-Null
'完成'
