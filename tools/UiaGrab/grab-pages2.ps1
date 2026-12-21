# 批量抓页 v2：窗口置顶 + 鼠标点击侧栏 + PrintWindow 截图 + UIA 控件树
param(
    [int]$ProcId = 0,
    [string]$Exe = 'E:\BaiduNetdiskDownload\速剪AI\速剪AI破解版\运行版\SujianAI.exe',
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab',
    [string]$Only = ''
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Runtime.InteropServices;
public class W3{
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr hdc,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool GetClientRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int hh,uint f);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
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
   SetCursorPos(x,y); System.Threading.Thread.Sleep(120);
   mouse_event(0x0002,0,0,0,UIntPtr.Zero); System.Threading.Thread.Sleep(40);
   mouse_event(0x0004,0,0,0,UIntPtr.Zero);}
 public static bool Top(IntPtr h,int x,int y,int w,int hh){
   return SetWindowPos(h,new IntPtr(-1),x,y,w,hh,0x0040);}
 public static bool Untop(IntPtr h){
   return SetWindowPos(h,new IntPtr(-2),0,0,0,0,0x0003);}
}
'@

function Shot([IntPtr]$h, [string]$path) {
    $r = New-Object W3+RECT
    [W3]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $hh = $r.B - $r.T
    if ($w -le 0 -or $hh -le 0) { return $false }
    $bmp = New-Object System.Drawing.Bitmap $w, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    $ok = [W3]::PrintWindow($h, $hdc, 2)
    $g.ReleaseHdc($hdc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    return $ok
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

New-Item -ItemType Directory -Path "$OutDir\pages" -Force | Out-Null

if ($ProcId -le 0) {
    $p = Start-Process -FilePath $Exe -PassThru
    $ProcId = $p.Id
    Start-Sleep -Seconds 14
}
$h = [W3]::Find([uint32]$ProcId)
if ($h -eq [IntPtr]::Zero) { '未找到可见窗口'; exit 2 }
[W3]::Top($h, 60, 30, 1600, 900) | Out-Null
Start-Sleep -Milliseconds 1200
[W3]::SetForegroundWindow($h) | Out-Null

$procIdLocal = $ProcId
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $procIdLocal)
$ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$win = $null
foreach ($w in $ws) { if (-not $w.Current.IsOffscreen) { $win = $w; break } }
if (-not $win) { '无可见窗口(UIA)'; exit 3 }

$pages = @(
    @{ file = '01-home';        label = '首页' },
    @{ file = '02-duanju';      label = '短剧解说' },
    @{ file = '03-yingshi';     label = '影视解说' },
    @{ file = '04-quchong-jy';  label = '二创去重 · 剪映版' },
    @{ file = '05-quchong-zc';  label = '二创去重 · 直出版' },
    @{ file = '06-p-duanju-jy'; label = '批量二创去重 [剪映版]' },
    @{ file = '07-p-duanju-zc'; label = '批量二创去重 [直出版]' },
    @{ file = '08-p-jieshuo';   label = '批量生成短剧解说' },
    @{ file = '09-tools';       label = '常用工具' },
    @{ file = '10-aimodel';     label = 'AI模型配置' },
    @{ file = '11-peiyin';      label = '配音管理' },
    @{ file = '12-jianyingcfg'; label = '导出剪映配置' },
    @{ file = '13-zimu';        label = '字幕提取配置' },
    @{ file = '14-demo';        label = '演示功能' }
)
if ($Only) { $pages = $pages | Where-Object { $_.file -like "*$Only*" -or $_.label -like "*$Only*" } }

$report = @()
foreach ($pg in $pages) {
    $tc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $pg.label)
    $el = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $tc)
    if (-not $el) { $report += "$($pg.file) 未找到 '$($pg.label)'"; continue }
    $r = $el.Current.BoundingRectangle
    $cx = [int]($r.X + $r.Width / 2); $cy = [int]($r.Y + $r.Height / 2)
    [W3]::Click($cx, $cy)
    Start-Sleep -Milliseconds 2200
    $budget = @{ n = 20000 }
    $tree = Walk $win 0 26 $budget
    [System.IO.File]::WriteAllText((Join-Path $OutDir "pages\$($pg.file).json"), ($tree | ConvertTo-Json -Depth 40), [System.Text.Encoding]::UTF8)
    $null = Shot $h (Join-Path $OutDir "pages\$($pg.file).png")
    $script:cnt = 0
    function Cnt($x) { $script:cnt = $script:cnt + 1; foreach ($k in $x.kids) { Cnt $k } }
    Cnt $tree
    $sz = (Get-Item (Join-Path $OutDir "pages\$($pg.file).png")).Length
    $report += "$($pg.file)`t$($pg.label)`t点击($cx,$cy)`t节点=$($script:cnt)`tpng=$sz"
    "$($pg.file) 节点=$($script:cnt) png=$sz"
}
$report | Out-File (Join-Path $OutDir 'pages\_report.txt') -Encoding UTF8
[W3]::Untop($h) | Out-Null
'完成'
