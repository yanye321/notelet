# Notelet 品牌资源

图形标是一张端正的便签：右下角翘起，纸上有两行字和行尾的光标，表示"打开就能写"。

## 规格

| 角色 | 值 |
| --- | --- |
| 纸面 | 左上 `#6F98FF` 到右下 `#8890FF` 的极弱对角渐变 |
| 翘角 | `#D0D8FF`，切边 16（纸边长 72） |
| 两行字 | `#FFFFFF` |
| 光标 | `#45D19A` |
| 字标（浅底 / 深底） | `#2D3142` / `#F2F4F8` |
| 字标字体 | Quicksand Bold（SIL OFL 1.1），已转成路径，不需要安装字体 |
| macOS 底板 | `#FFFFFF`，1024 画布内 824 圆角方块，圆角 185 |
| GitHub 头像底色 | `#F3F6FF` |

图形标坐标系是 100×100，纸占 14..86。`notelet-mark.svg` 裁到 10..90，纸占画布 90%，和常见 Windows 应用图标的留白一致（实测 7-Zip、Bandizip 等的 256px 图标内容约占 90%）。不超过 24px 时用 `notelet-mark-small.svg`，裁到 11..89，纸能多占几个像素。两者只裁留白，图形不变。

## 文件

`assets/brand/`（源文件）

| 文件 | 用途 |
| --- | --- |
| `notelet-mark.svg` | 彩色图形标，透明底 |
| `notelet-mark-small.svg` | 同上，24px 及以下用的紧裁切 |
| `notelet-mark-mono.svg` / `-small.svg` | 纯黑单色，字与光标镂空 |
| `notelet-app-macos.svg` | macOS 应用图标母版 |
| `notelet-avatar.svg` | GitHub 头像母版 |
| `notelet-logo.svg` / `notelet-logo-dark.svg` | 横版组合标（浅底 / 深底） |
| `build.py` | 生成上面所有 SVG 和 `assets/icons/` 下的导出文件 |
| `wordmark.py` / `wordmark.json` | 字标转路径脚本与结果 |

`assets/icons/`（导出文件，不要手改）

| 文件 | 用途 |
| --- | --- |
| `windows/notelet.ico` | 应用图标，16–256 共 9 个尺寸；≤64 为 BMP 帧，更大为 PNG 帧 |
| `windows/notelet-tray.ico` | 托盘图标，16–48，全部用紧裁切 |
| `macos/notelet.icns` | 应用图标，16–1024（含 @2x） |
| `macos/notelet-1024.png` | 同上的 1024 PNG，给需要 PNG 的打包工具用 |
| `macos/trayTemplate.png` / `@2x.png` | 菜单栏模板图（18 / 36px），纯黑加透明，系统会按深浅色自动着色 |
| `png/notelet-{16…1024}.png` | 透明底 PNG，网站 favicon 等通用场景用 |
| `social/github-avatar.png` | GitHub 头像，512 |
| `social/notelet-logo.png` / `-dark.png` | README 等处用的组合标位图 |

## 重新生成

需要 Python 3.10+，并且 PATH 上有 [resvg](https://github.com/linebender/resvg)：

```bash
python assets/brand/build.py
```

改颜色、翘角大小等参数，直接改 `build.py` 顶部的常量。只有换字体或字重时才需要重跑 `wordmark.py`，它额外依赖 `fonttools` 和 `uharfbuzz`，以及 [Quicksand](https://github.com/google/fonts/tree/main/ofl/quicksand) 的可变字体文件：

```bash
python assets/brand/wordmark.py path/to/Quicksand[wght].ttf
```
