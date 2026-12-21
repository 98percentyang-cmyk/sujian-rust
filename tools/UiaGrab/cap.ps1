# 通用窗口采集：按标题选窗口 → 置顶 → 可选按名称点击 → 滚动截图 + UIA 树
param(
    [int]$ProcId = 21168,
    [string]$Title = '',
    [string]$ClickName = '',
    [string]$Tag = 'cap',
    [int]$Steps = 0,
    [int]$Delta = -1200,
    [int]$TopW = 1600,
    [int]$TopH = 900,
    [switch]$Tree,
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Collections.Generic;using System.Runtime.InteropServices;using System.Text;
public class W6{
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr hdc,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int hh,uint f);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,int dx,int dy,uint d,UIntPtr e);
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
 public static void Wheel(int x,int y,int delta){
   SetCursorPos(x,y); System.Threading.Thread.Sleep(100);
   mouse_event(0x0800,0,0,(uint)delta,UIntPtr.Zero);}
 public static bool Top(IntPtr h,int x,int y,int w,int hh){ return SetWindowPos(h,new IntPtr(-1),x,y,w,hh,0x0040);}
 public static bool Untop(IntPtr h){ return SetWindowPos(h,new IntPtr(-2),0,0,0,0,0x0003);}
}
'@
function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object W6+RECT
    [W6]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $hh = $r.B - $r.T
    if ($w -le 0 -or $hh -le 0) { return }
    $bmp = New-Object System.Drawing.Bitmap $w, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [W6]::PrintWindow($h, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
function SafeInt($v, $dflt = 0) {
    try { $d = [double]$v
        if ([double]::IsNaN($d) -or [double]::IsInfinity($d)) { return $dflt }
        if ($d -gt 20000 -or $d -lt -20000) { return $dflt }
        return [int]$d } catch { return $dflt }
}
function Elem($el, $depth) {
    $r = $null; $type = ''; $name = ''; $autoId = ''; $cls = ''
    try { $r = $el.Current.BoundingRectangle } catch { }
    try { $type = $el.Current.ControlType.ProgrammaticName -replace 'ControlType\.', '' } catch { }
    try { $name = [string]$el.Current.Name } catch { }
    try { $autoId = [string]$el.Current.AutomationId } catch { }
    try { $cls = [string]$el.Current.ClassName } catch { }
    $x = 0; $y = 0; $w = 0; $h = 0
    if ($r) { $x = SafeInt $r.X; $y = SafeInt $r.Y; $w = SafeInt $r.Width; $h = SafeInt $r.Height }
    return [ordered]@{ depth = $depth; type = $type; name = $name; autoId = $autoId; cls = $cls;
                       x = $x; y = $y; w = $w; h = $h; kids = @() }
}
function Walk($el, $depth, $maxDepth, $budget) {
    if ($depth -gt $maxDepth -or $budget.n -le 0) { return $null }
    $budget.n = $budget.n - 1
    $node = Elem $el $depth
    $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
    $c = $walker.GetFirstChild($el)
    while ($null -ne $c -and $budget.n -gt 0) {
        $cn = Walk $c ($depth + 1) $maxDepth $budget
        if ($cn) { $node.kids += $cn }
        $c = $walker.GetNextSibling($c)
    }
    return $node
}

$hs = [W6]::List([uint32]$ProcId)
$h = [IntPtr]::Zero
foreach ($x in $hs) { if ([W6]::TitleOf($x) -like "*$Title*") { $h = $x; break } }
if ($h -eq [IntPtr]::Zero) { "未找到标题含 '$Title' 的窗口"; $hs | ForEach-Object { [W6]::TitleOf($_) }; exit 2 }
"窗口: $([W6]::TitleOf($h))"
[W6]::ShowWindow($h, 9) | Out-Null
[W6]::Top($h, 60, 30, $TopW, $TopH) | Out-Null
Start-Sleep -Milliseconds 1000

if ($ClickName) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcId)
    $win = $null
    $ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
    foreach ($w in $ws) { if ($w.Current.NativeWindowHandle -eq $h.ToInt32()) { $win = $w; break } }
    if ($win) {
        $tc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $ClickName)
        $el = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $tc)
        if ($el) {
            $r = $el.Current.BoundingRectangle
            [W6]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
            "已点击 $ClickName"
            Start-Sleep -Milliseconds 2000
        } else { "窗口内未找到 '$ClickName'" }
    } else { '未匹配到 UIA 窗口' }
}

$r = New-Object W6+RECT
[W6]::GetWindowRect($h, [ref]$r) | Out-Null
$ax = [int](($r.L + $r.R) / 2); $ay = [int](($r.T + $r.B) / 2 + 100)
Shot $h (Join-Path $OutDir "$Tag`_00.png")
"截图 $Tag`_00.png"
for ($i = 1; $i -le $Steps; $i++) {
    [W6]::Wheel($ax, [Math]::Min($ay, $r.B - 60), $Delta)
    Start-Sleep -Milliseconds 850
    Shot $h (Join-Path $OutDir ("{0}_{1:d2}.png" -f $Tag, $i))
}
if ($Steps -gt 0) { "截图 共 $($Steps + 1) 张" }

if ($Tree) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcId)
    $ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
    foreach ($w in $ws) {
        if ($w.Current.NativeWindowHandle -eq $h.ToInt32()) {
            $budget = @{ n = 20000 }
            $tree = Walk $w 0 26 $budget
            [System.IO.File]::WriteAllText((Join-Path $OutDir "$Tag`_tree.json"), ($tree | ConvertTo-Json -Depth 40), [System.Text.Encoding]::UTF8)
            "控件树已存 $Tag`_tree.json"
            break
        }
    }
}
[W6]::Untop($h) | Out-Null
'完成'
