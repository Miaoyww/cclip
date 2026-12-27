# 把 assets/icon.svg 转换成 assets/icon.png（256×256）与 assets/icon.ico（16/32/48/64/256）。
# 需要本机有 Chrome 或 Edge（用无头浏览器做 SVG 光栅化，透明背景）。

$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
$svgPath = Join-Path $root "assets\icon.svg"
if (-not (Test-Path -LiteralPath $svgPath)) { throw "找不到 $svgPath" }

$chrome = @(
    "C:\Program Files\Google\Chrome\Application\chrome.exe",
    "C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    "C:\Program Files\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $chrome) { throw "找不到 Chrome 或 Edge，无法光栅化 SVG" }

$sizes = @(16, 32, 48, 64, 256)
$tmp = [IO.Path]::GetTempPath()
$svgUrl = "file:///" + ($svgPath -replace '\\', '/')

foreach ($size in $sizes) {
    $htmlPath = Join-Path $tmp "nonsclip-icon-$size.html"
    $pngPath = Join-Path $tmp "nonsclip-icon-$size.png"
    $html = "<!doctype html><html><body style=`"margin:0;background:transparent;overflow:hidden`"><img src=`"$svgUrl`" width=`"$size`" height=`"$size`" style=`"display:block`"></body></html>"
    [IO.File]::WriteAllText($htmlPath, $html)
    $htmlUrl = "file:///" + ($htmlPath -replace '\\', '/')
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    & $chrome --headless=new --disable-gpu --hide-scrollbars --default-background-color=00000000 --window-size=$size,$size --screenshot="$pngPath" $htmlUrl 2>$null | Out-Null
    $ErrorActionPreference = $previous
    if (-not (Test-Path -LiteralPath $pngPath)) { throw "渲染 $size×$size 失败" }
}

Copy-Item -LiteralPath (Join-Path $tmp "nonsclip-icon-256.png") -Destination (Join-Path $root "assets\icon.png") -Force

# 打包 ICO：每个尺寸一条 PNG 压缩条目（Windows Vista+ 支持）。
$images = New-Object 'object[]' $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $images[$i] = [IO.File]::ReadAllBytes((Join-Path $tmp "nonsclip-icon-$($sizes[$i]).png"))
}
$stream = New-Object IO.MemoryStream
$writer = New-Object IO.BinaryWriter($stream)
$writer.Write([uint16]0)
$writer.Write([uint16]1)
$writer.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $size = $sizes[$i]
    $dim = if ($size -eq 256) { 0 } else { $size }
    $writer.Write([byte]$dim)
    $writer.Write([byte]$dim)
    $writer.Write([byte]0)
    $writer.Write([byte]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]32)
    $writer.Write([uint32]$images[$i].Length)
    $writer.Write([uint32]$offset)
    $offset += $images[$i].Length
}
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $writer.Write($images[$i])
}
$writer.Flush()
[IO.File]::WriteAllBytes((Join-Path $root "assets\icon.ico"), $stream.ToArray())

Write-Host "wrote assets\icon.png (256x256) and assets\icon.ico (16/32/48/64/256)"
