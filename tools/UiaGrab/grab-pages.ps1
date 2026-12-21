# 自动切页抓取：点侧栏 → 抓控件树 + 截图
# 用法: pwsh -NoProfile -Sta -File grab-pages.ps1 -ProcId 1234
param(
    [int]$ProcId = 0,
    [string]$Exe = 'E:\BaiduNetdiskDownload\速剪AI\速剪AI破解版\运行版\SujianAI.exe',
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Path "$OutDir\pages" -Force | Out-Null

Add-Type @'
using System;using System.Runtime.InteropServices;
public class U{
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int hh,bool r);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 public delegate bool EnumProc(IntPtr h,IntPtr l);}
'@

function Click($x, $y) {
    [U]::SetCursorPos([int]$x, [int]$y) | Out-Null
    Start-Sleep -Milliseconds 120
    [U]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    [U]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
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

function Shot($rect, $path) {
    try {
        $w = [int]$rect.Width; $h = [int]$rect.Height
        if ($w -le 0 -or $h -le 0) { return }
        $bmp = New-Object System.Drawing.Bitmap $w, $h
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen([int]$rect.X, [int]$rect.Y, 0, 0, $bmp.Size)
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
    } catch { }
}

# ---- 进程与窗口
if ($ProcId -le 0) {
    $p = Start-Process -FilePath $Exe -PassThru
    $ProcId = $p.Id
    Start-Sleep -Seconds 12
}
$hs = New-Object System.Collections.ArrayList
$cb = [U+EnumProc]{ param($h, $l)
    $q = 0; [U]::GetWindowThreadProcessId($h, [ref]$q) | Out-Null
    if ($q -eq $ProcId -and [U]::IsWindowVisible($h)) { $hs.Add($h) | Out-Null }
    return $true }
[U]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
foreach ($h in $hs) { [U]::ShowWindow($h, 9) | Out-Null; [U]::MoveWindow($h, 40, 20, 1600, 900, $true) | Out-Null; [U]::SetForegroundWindow($h) | Out-Null }
Start-Sleep -Seconds 2

$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcId)
$ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$win = $null
foreach ($w in $ws) { if (-not $w.Current.IsOffscreen) { $win = $w; break } }
if (-not $win) { '无可见窗口'; exit 2 }
$wr = $win.Current.BoundingRectangle
"窗口 $([int]$wr.X),$([int]$wr.Y) $(SafeInt $wr.Width)x$(SafeInt $wr.Height)"

# ---- 侧栏页面（名称, 名称匹配）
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
    @{ file = '13-zimu';        label = '字幕提取配置' }
)

$report = @()
foreach ($pg in $pages) {
    $el = $null
    $tc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $pg.label)
    $el = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $tc)
    if (-not $el) { $report += "$($pg.file)  未找到元素 '$($pg.label)'"; continue }
    try {
        $r = $el.Current.BoundingRectangle
        $cx = [int]($r.X + $r.Width / 2)
        $cy = [int]($r.Y + $r.Height / 2)
        Click $cx $cy
    } catch {
        $report += "$($pg.file)  点击失败: $($_.Exception.Message)"; continue
    }
    Start-Sleep -Milliseconds 1800
    $budget = @{ n = 15000 }
    $tree = Walk $win 0 26 $budget
    [System.IO.File]::WriteAllText((Join-Path $OutDir "pages\$($pg.file).json"), ($tree | ConvertTo-Json -Depth 40), [System.Text.Encoding]::UTF8)
    Shot $wr (Join-Path $OutDir "pages\$($pg.file).png")
    $n = 0
    function Cnt($x) { $script:n++; foreach ($k in $x.kids) { Cnt $k } }
    $script:n = 0; Cnt $tree
    $report += "$($pg.file)  点击($cx,$cy) 节点=$($script:n)"
    "抓取: $($pg.file)  节点=$($script:n)"
}
$report | Out-File (Join-Path $OutDir 'pages\_report.txt') -Encoding UTF8
"完成，输出目录 $OutDir\pages"
