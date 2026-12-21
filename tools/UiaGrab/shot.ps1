# 截取指定标题窗口的真实画面（PrintWindow，避免被前台窗口遮挡）
param(
  [string]$Title = '速剪',
  [string]$Out = 'C:\sr-out-test\shot.png',
  [int]$Wait = 2,
  [string]$Proc = ''
)
Add-Type -AssemblyName System.Drawing
$sig = @'
using System;
using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  public struct RECT { public int L, T, R, B; }
}
'@
if (-not ('W' -as [type])) { Add-Type -TypeDefinition $sig }

$cands = Get-Process | Where-Object {
  ($_.MainWindowHandle -ne 0) -and
  ($Proc -eq '' -or $_.ProcessName -eq $Proc) -and
  ($_.MainWindowTitle -like "*$Title*")
}
$pick = $null; $best = 0
foreach ($c in $cands) {
  $r = New-Object W+RECT
  [W]::GetWindowRect($c.MainWindowHandle, [ref]$r) | Out-Null
  $area = ($r.R - $r.L) * ($r.B - $r.T)
  if ($area -gt $best) { $best = $area; $pick = $c }
}
if (-not $pick) { Write-Output "未找到标题含 $Title 的窗口"; exit 1 }
$h = $pick.MainWindowHandle
[W]::SetWindowPos($h, [IntPtr](-1), 0, 0, 0, 0, 0x0001 -bor 0x0002) | Out-Null
[W]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Seconds $Wait

$r = New-Object W+RECT
[W]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.R - $r.L; $hh = $r.B - $r.T
if ($w -le 200 -or $hh -le 200) { Write-Output "窗口尺寸过小 ${w}x${hh}，跳过"; exit 2 }

$bmp = New-Object System.Drawing.Bitmap($w, $hh)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [W]::PrintWindow($h, $hdc, 2)
$g.ReleaseHdc($hdc); $g.Dispose()
New-Item -ItemType Directory -Force -Path (Split-Path $Out) | Out-Null
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "saved=$Out ok=$ok size=${w}x${hh} proc=$($pick.ProcessName) title=$($pick.MainWindowTitle)"
