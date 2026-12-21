# 打包 Windows 便携版：release 构建 → 目录里放 exe、空的 portable 文件、README 与许可证 → zip。产物在 target/bundle/。
#
# 有 portable 文件时数据存在程序目录的 data/ 下，整个目录可以拷走（见 docs/platforms.md）。
#
# 用法：
#   pwsh -File scripts/package-windows.ps1              # 构建并打包
#   pwsh -File scripts/package-windows.ps1 -SkipBuild   # 用现有的 target/release/notelet.exe 打包
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$name = 'Notelet'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$folder = "$name-$version-windows-x64"
$out = 'target/bundle'
$staging = Join-Path $out $folder
$zip = Join-Path $out "$folder.zip"
$exe = 'target/release/notelet.exe'

if (-not $SkipBuild) {
    cargo build --release --locked -p notelet-app
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
}
if (-not (Test-Path $exe)) { throw "$exe not found; build first or drop -SkipBuild" }

Remove-Item $staging, $zip -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $staging -Force | Out-Null

Copy-Item $exe (Join-Path $staging 'Notelet.exe')
# 空文件即可：程序只看它在不在。
New-Item -ItemType File -Path (Join-Path $staging 'portable') | Out-Null
Copy-Item LICENSE, THIRD-PARTY-NOTICES.md, README.md, README.en.md, CHANGELOG.md $staging

# zip 里带一层同名目录，解压后不会把文件散在当前目录。
Compress-Archive -Path $staging -DestinationPath $zip -CompressionLevel Optimal

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content -Path "$zip.sha256" -Value "$hash  $folder.zip" -NoNewline -Encoding ascii

'{0} ({1:N1} MB)' -f $zip, ((Get-Item $zip).Length / 1MB)
"sha256 $hash"
