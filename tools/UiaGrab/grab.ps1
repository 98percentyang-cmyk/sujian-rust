# 启动（或复用）原版，抓取主窗口真实控件树 + 截图
# 用法: pwsh -NoProfile -Sta -File grab.ps1 [-Pid 1234] [-Wait 10]
param(
    [int]$ProcId = 0,
    [string]$Exe = 'E:\BaiduNetdiskDownload\速剪AI\速剪AI破解版\运行版\SujianAI.exe',
    [int]$Wait = 12,
    [string]$OutDir = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\ui-grab'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Path "$OutDir\shots" -Force | Out-Null

Add-Type @'
using System;using System.Runtime.InteropServices;
public class W{
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 public delegate bool EnumProc(IntPtr h,IntPtr l);}
'@

function SafeInt($v, $dflt = 0) {
    try {
        $d = [double]$v
        if ([double]::IsNaN($d) -or [double]::IsInfinity($d)) { return $dflt }
        if ($d -gt 20000 -or $d -lt -20000) { return $dflt }
        return [int]$d
    } catch { return $dflt }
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
    } catch { "截图失败: $($_.Exception.Message)" }
}

function Elem($el, $depth) {
    $r = $null; $type = ''; $name = ''; $autoId = ''; $cls = ''; $usable = $false
    try { $r = $el.Current.BoundingRectangle } catch { }
    try { $type = $el.Current.ControlType.ProgrammaticName -replace 'ControlType\.', '' } catch { }
    try { $name = [string]$el.Current.Name } catch { }
    try { $autoId = [string]$el.Current.AutomationId } catch { }
    try { $cls = [string]$el.Current.ClassName } catch { }
    try { $usable = ($el.Current.IsEnabled -and (-not $el.Current.IsOffscreen)) } catch { }
    $x = 0; $y = 0; $w = 0; $h = 0
    if ($r) { $x = SafeInt $r.X; $y = SafeInt $r.Y; $w = SafeInt $r.Width; $h = SafeInt $r.Height }
    return [ordered]@{ depth = $depth; type = $type; name = $name; autoId = $autoId; cls = $cls;
                       x = $x; y = $y; w = $w; h = $h; usable = $usable; kids = @() }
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

# 进程
if ($ProcId -gt 0) { $procId = $ProcId } else {
    $p = Start-Process -FilePath $Exe -PassThru
    $procId = $p.Id
    "已启动 PID=$procId，等待 $Wait 秒 ..."
    Start-Sleep -Seconds $Wait
}

# 恢复窗口（程序可能最小化到 -32000）
$list = New-Object System.Collections.ArrayList
$cb = [W+EnumProc]{ param($h, $l)
    $q = 0; [W]::GetWindowThreadProcessId($h, [ref]$q) | Out-Null
    if ($q -eq $procId) { $list.Add($h) | Out-Null }
    return $true }
[W]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
foreach ($h in $list) {
    if ([W]::IsWindowVisible($h)) { [W]::ShowWindow($h, 9) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null }
}
Start-Sleep -Seconds 2

$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $procId)
$ws = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$win = $null
foreach ($w in $ws) { if (-not $w.Current.IsOffscreen) { $win = $w; break } }
if (-not $win -and $ws.Count -gt 0) { $win = $ws[0] }
if (-not $win) { '未找到主窗口'; exit 2 }

$wr = $win.Current.BoundingRectangle
"窗口: $($win.Current.Name)  $(SafeInt $wr.Width)x$(SafeInt $wr.Height) @ $(SafeInt $wr.X),$(SafeInt $wr.Y)"
Shot $wr (Join-Path $OutDir 'shots\main.png')

$budget = @{ n = 12000 }
$tree = Walk $win 0 24 $budget
[System.IO.File]::WriteAllText((Join-Path $OutDir 'main-window.json'), ($tree | ConvertTo-Json -Depth 40), [System.Text.Encoding]::UTF8)

$acc = New-Object System.Collections.ArrayList
function Flatten($n, $a) { $a.Add($n) | Out-Null; foreach ($k in $n.kids) { Flatten $k $a } }
Flatten $tree $acc
"控件节点数: $($acc.Count)"
$acc | Group-Object type | Sort-Object Count -Descending | Select-Object -First 10 Count, Name | Format-Table -AutoSize | Out-String -Width 90
"--- 有文字节点（前 40）---"
$acc | Where-Object { $_.name -and $_.name.Trim() } | Select-Object -First 40 type, name, x, y, w, h | Format-Table -AutoSize | Out-String -Width 150
