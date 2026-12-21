# 把 SujianAI.g.resources 里的 BAML 还原成 XAML 文本
# 用法: pwsh -NoProfile -Sta -File dump.ps1
$ErrorActionPreference = 'Continue'
Add-Type -AssemblyName PresentationFramework
Add-Type -AssemblyName PresentationCore
Add-Type -AssemblyName WindowsBase

$res  = 'E:\BaiduNetdiskDownload\速剪AI\速剪AI破解版\源码工程\SujianAI.g.resources'
$out  = 'E:\BaiduNetdiskDownload\速剪AI\速剪Rust\docs\xaml'
New-Item -ItemType Directory -Path $out -Force | Out-Null
New-Item -ItemType Directory -Path "$out\_raw" -Force | Out-Null

$fs = [System.IO.File]::OpenRead($res)
$rr = New-Object System.Resources.ResourceReader($fs)
$items = @{}
foreach ($e in $rr) { $items[$e.Key] = $e.Value }
$rr.Close(); $fs.Close()

$ok = 0; $fail = 0; $report = @()
foreach ($k in ($items.Keys | Sort-Object)) {
    if ($k -notlike '*.baml') { continue }
    $flat = $k -replace '[/\\]', '_' -replace '\.baml$', ''
    try {
        $fs2 = [System.IO.File]::OpenRead($res)
        $rr2 = New-Object System.Resources.ResourceReader($fs2)
        # GetResourceData(string name, out string type, out byte[] data)
        $mi = [System.Resources.ResourceReader].GetMethod('GetResourceData')
        $argList = New-Object 'object[]' 3
        $argList[0] = [string]$k
        $argList[1] = [string]''
        $argList[2] = $null
        $mi.Invoke($rr2, $argList) | Out-Null
        [byte[]]$bytes = $argList[2]
        $rr2.Close(); $fs2.Close()

        # 原样存一份 BAML 字节，便于后续二次解析
        [System.IO.File]::WriteAllBytes((Join-Path "$out\_raw" "$flat.baml"), $bytes)

        $xaml = $null
        # 尝试 1：整段直接加载
        try {
            $ms = New-Object System.IO.MemoryStream(,$bytes)
            $obj = [System.Windows.Markup.XamlReader]::Load($ms)
            $xaml = [System.Windows.Markup.XamlWriter]::Save($obj)
        } catch {
            # 尝试 2：跳过 4 字节长度前缀
            $ms2 = New-Object System.IO.MemoryStream(,$bytes[4..($bytes.Length-1)])
            $obj2 = [System.Windows.Markup.XamlReader]::Load($ms2)
            $xaml = [System.Windows.Markup.XamlWriter]::Save($obj2)
        }
        [System.IO.File]::WriteAllText((Join-Path $out "$flat.xaml"), $xaml, [System.Text.Encoding]::UTF8)
        $ok++
        $report += [pscustomobject]@{ name = $k; ok = $true; chars = $xaml.Length; err = '' }
    } catch {
        $fail++
        $report += [pscustomobject]@{ name = $k; ok = $false; chars = 0; err = $_.Exception.Message }
    }
}

$report | Sort-Object ok, name | Export-Csv -Path (Join-Path $out '_report.csv') -NoTypeInformation -Encoding UTF8
"成功: $ok   失败: $fail   输出: $out"
