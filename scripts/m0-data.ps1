# 生成 M0 验证门用的大文本样例，输出到 target/m0-data（不进版本库）。
#   log-10mb.log        多行日志，约 10 万行
#   json-min-10mb.json  单行压缩 JSON
#   json-pretty.json    同一份 JSON 的格式化版本，几十万行
#   cjk.md              中英混排样例，用于检查字形回退与对齐
param(
    [string]$OutDir = (Join-Path $PSScriptRoot '..\target\m0-data')
)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$utf8 = New-Object System.Text.UTF8Encoding($false)

# 多行日志
$log = New-Object System.Text.StringBuilder
$i = 0
while ($log.Length -lt 10MB) {
    $ts = [DateTime]::new(2026, 12, 18).AddMilliseconds($i * 37).ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
    [void]$log.Append("$ts INFO  [worker-$($i % 16)] request id=$i path=/api/v1/items/$($i % 977) status=200 latency_ms=$($i % 250)`n")
    $i++
}
[IO.File]::WriteAllText((Join-Path $OutDir 'log-10mb.log'), $log.ToString(), $utf8)

# 压缩 JSON 与格式化 JSON
$min = New-Object System.Text.StringBuilder
$pretty = New-Object System.Text.StringBuilder
[void]$min.Append('[')
[void]$pretty.Append("[`n")
$i = 0
while ($min.Length -lt 10MB) {
    if ($i -gt 0) { [void]$min.Append(','); [void]$pretty.Append(",`n") }
    [void]$min.Append("{`"id`":$i,`"name`":`"item-$i`",`"tags`":[`"a`",`"b`"],`"price`":$($i % 1000).25,`"active`":true}")
    [void]$pretty.Append("  {`n    `"id`": $i,`n    `"name`": `"item-$i`",`n    `"tags`": [`n      `"a`",`n      `"b`"`n    ],`n    `"price`": $($i % 1000).25,`n    `"active`": true`n  }")
    $i++
}
[void]$min.Append(']')
[void]$pretty.Append("`n]`n")
[IO.File]::WriteAllText((Join-Path $OutDir 'json-min-10mb.json'), $min.ToString(), $utf8)
[IO.File]::WriteAllText((Join-Path $OutDir 'json-pretty.json'), $pretty.ToString(), $utf8)

# 中英混排
$cjk = @"
# 中英混排 Mixed CJK

| 列 Column | 值 Value |
| --- | --- |
| 名称 name | 临时文本工作台 |
| 等宽 mono | 0123456789 |

中文汉字一二三四五六七八九十
ABCDEFGHIJ abcdefghij 0123456789
全角标点：，。；：？！“”（）【】
日本語 ひらがな カタカナ / 한국어
"@
[IO.File]::WriteAllText((Join-Path $OutDir 'cjk.md'), $cjk.Replace("`r`n", "`n"), $utf8)

Get-ChildItem $OutDir | Select-Object Name, Length
