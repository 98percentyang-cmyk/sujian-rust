# 按名称点击（优先 InvokePattern / SelectionItemPattern，回退鼠标）
param(
    [int]$ProcId = 21168,
    [string]$Name = '确定',
    [int]$Index = 0
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Runtime.InteropServices;
public class W4{
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 public static void Click(int x,int y){
   SetCursorPos(x,y); System.Threading.Thread.Sleep(120);
   mouse_event(0x0002,0,0,0,UIntPtr.Zero); System.Threading.Thread.Sleep(40);
   mouse_event(0x0004,0,0,0,UIntPtr.Zero);}
}
'@
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcId)
# 先在所有顶层窗口（含弹窗）里找
$wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$tc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $Name)
$hits = @()
foreach ($w in $wins) {
    $found = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, $tc)
    foreach ($f in $found) { $hits += $f }
}
"命中 $($hits.Count) 个 '$Name'"
if ($hits.Count -eq 0) { exit 2 }
$el = $hits[[Math]::Min($Index, $hits.Count - 1)]
$ct = ''; $r = $null
try { $ct = $el.Current.ControlType.ProgrammaticName } catch { }
try { $r = $el.Current.BoundingRectangle } catch { }
"选中: type=$ct rect=$([int]$r.X),$([int]$r.Y) $([int]$r.Width)x$([int]$r.Height)"
$done = $false
try {
    $ip = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $ip.Invoke(); $done = $true; '通过 InvokePattern 点击'
} catch { }
if (-not $done) {
    try {
        $sp = $el.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
        $sp.Select(); $done = $true; '通过 SelectionItemPattern 选中'
    } catch { }
}
if (-not $done) {
    try {
        $c = $el.GetClickablePoint()
        [W4]::Click([int]$c.X, [int]$c.Y); $done = $true; "通过鼠标点击 ($([int]$c.X),$([int]$c.Y))"
    } catch {
        if ($r) { [W4]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); $done = $true; '通过矩形中心点击' }
    }
}
Start-Sleep -Milliseconds 600
"完成 ok=$done"
