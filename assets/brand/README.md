# Notelet 品牌资源

图形标是一张端正的便签：右下角翘起，纸上有两行字和行尾的光标，表示"打开就能写"。

## 规格

| 角色 | 值 |
| --- | --- |
| 纸面 | 左上 `#5B9DFF` 到右下 `#8C7BFF` 的对角渐变 |
| 翘角 | `#CFC8FF`，切边 16（纸边长 72） |
| 两行字 | `#FFFFFF` |
| 光标 | `#45D19A` |
| 字标（浅底 / 深底） | `#2D3142` / `#F2F4F8` |
| 字标字体 | Quicksand Bold（SIL OFL 1.1），已转成路径，不需要安装字体 |
| macOS 图标 | 1024 画布内便签自己铺成 824 方块，没有底板 |
| GitHub 头像底色 | `#F3F6FF` |

图形标坐标系是 100×100，纸占 14..86。`notelet-mark.svg` 裁到 10..90，纸占画布 90%，和常见 Windows 应用图标的留白一致（实测 7-Zip、Bandizip 等的 256px 图标内容约占 90%）。64px 及以下不直接缩小矢量，而是由 `build.py` 的 `hinted_mark()` 按像素重新排版：纸边、两行字和光标都落在整数像素上，线和光标至少 2px 粗，元素之间至少隔 1px。直接缩小时边缘落在半像素上，任务栏里会发糊。

## 文件

`assets/brand/`（源文件）

| 文件 | 用途 |
| --- | --- |
| `notelet-mark.svg` | 彩色图形标，透明底 |
| `notelet-mark-mono.svg` / `-small.svg` | 纯黑单色，字与光标镂空；`-small` 是 macOS 菜单栏用的紧裁切 |
| `notelet-app-macos.svg` | macOS 应用图标母版 |
| `notelet-avatar.svg` | GitHub 头像母版 |
| `notelet-logo.svg` / `notelet-logo-dark.svg` | 横版组合标（浅底 / 深底） |
| `build.py` | 生成上面所有 SVG 和 `assets/icons/` 下的导出文件 |
| `wordmark.py` / `wordmark.json` | 字标转路径脚本与结果 |

`assets/icons/`（导出文件，不要手改）

| 文件 | 用途 |
| --- | --- |
| `windows/notelet.ico` | 应用图标，16–256 共 11 个尺寸（含 125% / 150% 缩放用的 30、36）；≤64 为按像素排版的 BMP 帧，更大为 PNG 帧 |
| `windows/notelet-tray.ico` | 托盘图标，16–48，全部是按像素排版的帧 |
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
