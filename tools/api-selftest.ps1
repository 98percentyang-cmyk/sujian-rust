<#
  速剪Rust 接口自检脚本
  用法：
    pwsh -File tools\api-selftest.ps1                        # 只测轻量接口
    pwsh -File tools\api-selftest.ps1 -WithTts -WithAsr -Video C:\path\a.mp4
  说明：真实跑一遍前端会调用的每个 /api 路由，逐条打印 PASS/FAIL，
        失败信息原样输出（不吞异常），退出码 = 失败条数。
#>
param(
  [string]$Base = 'http://127.0.0.1:7788',
  [string]$Video = '',
  [switch]$WithTts,
  [switch]$WithAsr,
  [int]$TimeoutSec = 60
)

$fail = 0
$rows = @()

function T($name, $method, $path, $body) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  try {
    $p = @{ Uri = "$Base$path"; Method = $method; TimeoutSec = $global:TimeoutSec; UseBasicParsing = $true }
    if ($null -ne $body) {
      $p.Body = ($body | ConvertTo-Json -Depth 8)
      $p.ContentType = 'application/json'
    }
    $r = Invoke-WebRequest @p
    $sw.Stop()
    $txt = ''
    if ($r.Content -is [byte[]]) { $txt = "bytes=$($r.Content.Length)" }
    else { $txt = ([string]$r.Content).Substring(0, [Math]::Min(90, ([string]$r.Content).Length)) }
    $script:rows += [pscustomobject]@{ ok = $true; name = $name; ms = [int]$sw.Elapsed.TotalMilliseconds; info = $txt -replace '\s+', ' ' }
  } catch {
    $sw.Stop()
    $script:fail++
    $script:rows += [pscustomobject]@{ ok = $false; name = $name; ms = [int]$sw.Elapsed.TotalMilliseconds; info = $_.Exception.Message }
  }
}

T '界面 index.html'      GET  '/'                $null
T '样式 app.css'         GET  '/app.css'         $null
T '脚本 app.js'          GET  '/app.js'          $null
T '状态 /api/state'      GET  '/api/state'       $null
T '环境自检 /api/doctor' POST '/api/doctor'      @{}
T '服务状态 /api/service' POST '/api/service'    @{ action = 'status' }
T '配置读取 /api/config'  POST '/api/config'     @{}
T '设置读取 /api/settings' POST '/api/settings'  @{}
T '目录浏览 /api/browse'  POST '/api/browse'     @{ path = ''; kind = 'video' }
T '分句工具 /api/tool'    POST '/api/tool'       @{ tool = 'split_lines'; text = '第一句。第二句。第三句。'; max_chars = 16 }
T '路径打开 /api/open'    POST '/api/open'       @{ path = '' }

if ($Video -ne '') {
  T '视频探测 /api/probe' POST '/api/probe' @{ path = $Video }
  if ($WithAsr) { $global:TimeoutSec = 1800; T '字幕识别 /api/asr' POST '/api/asr' @{ path = $Video } }
}
if ($WithTts) {
  $global:TimeoutSec = 420
  T '配音 /api/tts' POST '/api/tts' @{ text = '这是接口自检的试听句子。' }
}

$rows | Format-Table -AutoSize @{ n = '结果'; e = { if ($_.ok) { 'PASS' } else { 'FAIL' } } }, name, ms, info
"通过 {0} / 失败 {1}" -f ($rows.Count - $fail), $fail
exit $fail
