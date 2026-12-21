# 列出窗口内所有 Edit / ComboBox，并可设置指定 Edit 的值
param(
    [int]$ProcId = 21168,
    [string]$Title = '速剪AI智能剪辑软件',
    [string]$SetIndex = '',
    [string]$Value = '',
    [string]$ClickName = ''
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;using System.Collections.Generic;using System.Runtime.InteropServices;using System.Text;
public class W8{
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc e,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int hh,uint f);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint dx,uint dy,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern int GetWindowText(IntPtr h,StringBuilder s,int c);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 public static string TitleOf(IntPtr h){var sb=new StringBuilder(512);GetWindowText(h,sb,512);return sb.ToString();}
 public static List<IntPtr> List(uint pid){
   var res=new List<IntPtr>();
   EnumWindows(delegate(IntPtr h,IntPtr l){
     uint q; GetWindowThreadProcessId(h,out q);
     if(q==pid && IsWindowVisible(h)){ RECT r; GetWindowRect(h,out r);
       if((r.R-r.L)>80&&(r.B-r.T)>80) res.Add(h);}
     return true;},IntPtr.Zero);
   return res;}
 public static void Click(int x,int y){SetCursorPos(x,y);System.Threading.Thread.Sleep(120);
   mouse_event(0x0002,0,0,0,UIntPtr.Zero);System.Threading.Thread.Sleep(40);mouse_event(0x0004,0,0,0,UIntPtr.Zero);}
 public static bool Top(IntPtr h){return SetWindowPos(h,new IntPtr(-1),60,30,1600,900,0x0040);}
 public static bool Untop(IntPtr h){return SetWindowPos(h,new IntPtr(-2),0,0,0,0,0x0003);}
}
'@
$hs = [W8]::List([uint32]$ProcId)
$h = [IntPtr]::Zero
foreach ($x in $hs) { if ([W8]::TitleOf($x) -like "*$Title*") { $h = $x; break } }
if ($h -eq [IntPtr]::Zero) { '窗口未找到'; exit 2 }
[W8]::ShowWindow($h, 9) | Out-Null
[W8]::Top($h) | Out-Null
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
    if ($el) { $r = $el.Current.BoundingRectangle; [W8]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); "点击 $ClickName"; Start-Sleep -Milliseconds 1500 }
}
$ec = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
$edits = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $ec)
"Edit 数量: $($edits.Count)"
$i = 0
$list = @()
foreach ($e in $edits) {
    $r = $e.Current.BoundingRectangle
    $v = ''
    try { $vp = $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern); $v = $vp.Current.Value } catch { }
    $list += $e
    "[$i] id=$($e.Current.AutomationId) name=$($e.Current.Name) @ $([int]$r.X),$([int]$r.Y) $([int]$r.Width)x$([int]$r.Height) value='$v'"
    $i++
}
if ($SetIndex -ne '') {
    $idx = [int]$SetIndex
    if ($idx -lt $list.Count) {
        $e = $list[$idx]
        try {
            $vp = $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            $vp.SetValue($Value)
            "已设置 Edit[$idx] = '$Value'"
        } catch { "设置失败: $($_.Exception.Message)" }
    } else { "索引越界" }
}
[W8]::Untop($h) | Out-Null
'完成'
