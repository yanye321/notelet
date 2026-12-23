"""Notelet 品牌资源生成脚本：由几何参数生成全部 SVG 母版，再导出 PNG、ICO、ICNS。

依赖：Python 3.10+ 标准库，以及 PATH 上的 resvg（https://github.com/linebender/resvg）。
用法：python assets/brand/build.py

字标路径来自 wordmark.json（由 wordmark.py 用 Quicksand Bold 生成），这里不读字体。
"""

import json
import math
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

BRAND = Path(__file__).resolve().parent
ICONS = BRAND.parent / "icons"

# ---------------------------------------------------------------- 品牌参数

PAPER_FROM = "#5B9DFF"  # 纸面渐变起点（左上）
PAPER_TO = "#8C7BFF"  # 纸面渐变终点（右下）
FLAP = "#CFC8FF"  # 翘角
TEXT_LINE = "#FFFFFF"  # 两行字
CURSOR = "#45D19A"  # 光标
CURSOR_SMALL = "#5EE8B0"  # 小尺寸光标：调亮一点，和蓝色纸面拉开亮度差
INK = "#2D3142"  # 字标（浅底）
INK_ON_DARK = "#F2F4F8"  # 字标（深底）
AVATAR_BG = "#F3F6FF"  # GitHub 头像底色

CORNER = 16  # 翘角切边长度（纸边长 72）

# 独立图标（Windows 图标、透明底 PNG）的裁切：纸占画布 90%，与常见 Windows 应用图标的留白一致
MARK_VIEWBOX = "10 10 80 80"

# 小尺寸（≤ HINTED_MAX）不缩放矢量，按像素重新排版，见 hinted_mark()
HINTED_MAX = 64
HINTED_SIZES = (16, 20, 24, 30, 32, 36, 40, 48, 64)

# ---------------------------------------------------------------- 几何


def note_path(s: float = CORNER) -> str:
    c = 86 - s
    return f"M26 14 H74 Q86 14 86 26 V{c:g} L{c:g} 86 H26 Q14 86 14 74 V26 Q14 14 26 14 Z"


def flap_path(s: float = CORNER) -> str:
    c = 86 - s
    a = c + 0.3 * s
    m = c + 0.15 * s
    return f"M86 {c:g} Q{a:g} {c:g} {m:g} {m:g} Q{c:g} {a:g} {c:g} 86 Z"


LINES = (
    '<rect x="26" y="27" width="48" height="11" rx="5.5"/>'
    '<rect x="26" y="46" width="26" height="11" rx="5.5"/>'
)
CURSOR_RECT = '<rect x="58" y="41" width="9" height="22" rx="4.5"/>'


def mark_color(gid: str = "paper") -> str:
    """彩色图形标，100×100 坐标系，纸占 14..86。"""
    return (
        f'<defs><linearGradient id="{gid}" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0" stop-color="{PAPER_FROM}"/><stop offset="1" stop-color="{PAPER_TO}"/>'
        f"</linearGradient></defs>"
        f'<path d="{note_path()}" fill="url(#{gid})"/>'
        f'<path d="{flap_path()}" fill="{FLAP}"/>'
        f'<g fill="{TEXT_LINE}">{LINES}</g>'
        f'<g fill="{CURSOR}">{CURSOR_RECT}</g>'
    )


def mark_mono(fill: str = "#000000", mid: str = "cut") -> str:
    """单色图形标：纸实心，字、光标和翘角四周的缝镂空（真透明，可做 macOS 模板图）。"""
    return (
        f'<defs><mask id="{mid}" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="100">'
        f'<path d="{note_path()}" fill="#fff"/>'
        f'<path d="{flap_path()}" fill="#000" stroke="#000" stroke-width="5" stroke-linejoin="round"/>'
        f'<path d="{flap_path()}" fill="#fff"/>'
        f'<g fill="#000">{LINES}{CURSOR_RECT}</g>'
        f"</mask></defs>"
        f'<rect width="100" height="100" fill="{fill}" mask="url(#{mid})"/>'
    )


def svg(body: str, viewbox: str, width: float | None = None, height: float | None = None) -> str:
    size = ""
    if width is not None:
        size = f' width="{width:g}" height="{height if height is not None else width:g}"'
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{viewbox}"{size}>{body}</svg>\n'


def hinted_mark(n: int) -> str:
    """n×n 像素的彩色图形标：纸边、两行字、光标都落在整数像素上，线和光标比大图标细、至少 2px 粗。

    直接缩小矢量时，30px 的纸边和 4.4px 的字线都落在半个像素上，边缘变成半透明，任务栏里看着发糊。
    这里按纸的像素宽度重新取整各元素，并保证元素之间至少隔 1px。
    """
    margin = math.floor(n * 0.05 + 0.5)
    p = n - 2 * margin
    k = p / 72

    def px(v: float) -> int:
        return math.floor(v * k + 0.5)

    # 线和光标比大图标细（8 / 7 单位，大图标是 11 / 9），中心线不变；细线在小尺寸里白色占比更高，不发灰
    h = max(2, px(8))
    x0, l1_end, l2_end = px(12), px(60), px(38)
    l1_top = math.floor((13 + 5.5) * k - h / 2 + 0.5)
    l2_top = max(math.floor((32 + 5.5) * k - h / 2 + 0.5), l1_top + h + 1)
    cur_w = max(2, px(7))
    cur_x = max(math.floor(48.5 * k - cur_w / 2 + 0.5), l2_end + 1)
    cur_top = max(px(27), l1_top + h + 1)
    cur_bottom = max(px(49), l2_top + h + 1)
    radius, cut = max(2, px(12)), max(3, px(16))

    c = p - cut
    paper = (
        f"M{radius} 0 H{p - radius} Q{p} 0 {p} {radius} V{c} L{c} {p} H{radius} "
        f"Q0 {p} 0 {p - radius} V{radius} Q0 0 {radius} 0 Z"
    )
    a, m = c + 0.3 * cut, c + 0.15 * cut
    flap = f"M{p} {c} Q{a:g} {c} {m:g} {m:g} Q{c} {a:g} {c} {p} Z"
    # 两端只留 0.5px 圆角：半圆端头在 2–3px 粗的线上会糊成浅蓝
    r = 0.5
    return svg(
        f'<defs><linearGradient id="paper" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0" stop-color="{PAPER_FROM}"/><stop offset="1" stop-color="{PAPER_TO}"/>'
        f"</linearGradient></defs>"
        f'<g transform="translate({margin} {margin})">'
        f'<path d="{paper}" fill="url(#paper)"/>'
        f'<path d="{flap}" fill="{FLAP}"/>'
        f'<g fill="{TEXT_LINE}">'
        f'<rect x="{x0}" y="{l1_top}" width="{l1_end - x0}" height="{h}" rx="{r:g}"/>'
        f'<rect x="{x0}" y="{l2_top}" width="{l2_end - x0}" height="{h}" rx="{r:g}"/>'
        f"</g>"
        f'<rect x="{cur_x}" y="{cur_top}" width="{cur_w}" height="{cur_bottom - cur_top}" '
        f'rx="{r:g}" fill="{CURSOR_SMALL}"/>'
        f"</g>",
        f"0 0 {n} {n}",
        n,
    )


def macos_icon() -> str:
    """macOS 应用图标：1024 画布按 Apple 网格留 100 边距，便签自己就是 824 的方块，没有白底板。"""
    k = 824 / 72  # 纸边长 72 铺满 824
    offset = 100 - 14 * k
    return svg(
        '<defs><filter id="shadow" x="-10%" y="-10%" width="120%" height="125%">'
        '<feDropShadow dx="0" dy="8" stdDeviation="12" flood-color="#1E2340" flood-opacity="0.18"/>'
        "</filter></defs>"
        f'<g filter="url(#shadow)"><g transform="translate({offset:g} {offset:g}) scale({k:g})">{mark_color()}</g></g>',
        "0 0 1024 1024",
        1024,
    )

def avatar() -> str:
    """GitHub 头像：满版浅底，图形标居中，圆形裁切后纸角仍在圆内。"""
    return svg(
        f'<rect width="100" height="100" fill="{AVATAR_BG}"/>'
        f'<g transform="translate(10 10) scale(0.8)">{mark_color()}</g>',
        "0 0 100 100",
        512,
    )


def lockup(ink: str) -> str:
    """横版组合标：纸高 72，字标大写高 50，与纸面垂直居中，间距 22。"""
    word = json.loads((BRAND / "wordmark.json").read_text(encoding="utf-8"))
    cap = 50
    scale = cap / word["cap_height"]
    text_x = 72 + 22
    baseline = 36 + cap / 2
    width = text_x + word["advance"] * scale
    return svg(
        f'<g transform="translate(-14 -14)">{mark_color()}</g>'
        f'<path transform="translate({text_x:g} {baseline:g}) scale({scale:g})" fill="{ink}" d="{word["d"]}"/>',
        f"0 0 {width:.2f} 72",
        round(width * 3),
        72 * 3,
    )


# ---------------------------------------------------------------- 输出


def render(svg_path: Path, png_path: Path, size: int, height: int | None = None) -> None:
    png_path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["resvg", "-w", str(size), "-h", str(height or size), str(svg_path), str(png_path)],
        check=True,
    )


def decode_rgba(png: bytes) -> tuple[int, int, bytes]:
    """解码 resvg 输出的 8 位 RGBA、非隔行 PNG，返回 (宽, 高, 像素)。"""
    if png[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")

    pos, idat, width, height = 8, b"", 0, 0
    while pos < len(png):
        length, kind = struct.unpack(">I4s", png[pos : pos + 8])
        chunk = png[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", chunk)
            if (depth, color, interlace) != (8, 6, 0):
                raise ValueError(f"unsupported PNG format: depth={depth} color={color}")
        elif kind == b"IDAT":
            idat += chunk

    raw = zlib.decompress(idat)
    stride = width * 4
    out = bytearray()
    prev = bytearray(stride)
    for y in range(height):
        base = y * (stride + 1)
        kind = raw[base]
        line = bytearray(raw[base + 1 : base + 1 + stride])
        for i in range(stride):
            a = line[i - 4] if i >= 4 else 0
            b = prev[i]
            c = prev[i - 4] if i >= 4 else 0
            if kind == 1:
                line[i] = (line[i] + a) & 0xFF
            elif kind == 2:
                line[i] = (line[i] + b) & 0xFF
            elif kind == 3:
                line[i] = (line[i] + (a + b) // 2) & 0xFF
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[i] = (line[i] + pred) & 0xFF
        out += line
        prev = line
    return width, height, bytes(out)


def dib(png: bytes) -> bytes:
    """把 PNG 转成 ICO 里的 32 位 BMP 帧（自下而上的 BGRA + 全零 AND 掩码）。"""
    w, h, px = decode_rgba(png)
    header = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    rows = []
    for y in range(h - 1, -1, -1):
        row = bytearray()
        for x in range(w):
            r, g, b, a = px[(y * w + x) * 4 : (y * w + x) * 4 + 4]
            row += bytes((b, g, r, a))
        rows.append(bytes(row))
    mask_stride = ((w + 31) // 32) * 4
    return header + b"".join(rows) + bytes(mask_stride * h)


def write_ico(frames: dict[int, Path], out: Path) -> None:
    """多尺寸 ICO：≤64 用 BMP 帧兼容旧 API，更大的用 PNG 帧。"""
    blobs = []
    for size, path in sorted(frames.items()):
        data = path.read_bytes()
        blobs.append((size, data if size > 64 else dib(data)))

    offset = 6 + 16 * len(blobs)
    head = struct.pack("<HHH", 0, 1, len(blobs))
    entries, body = b"", b""
    for size, data in blobs:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset + len(body))
        body += data
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(head + entries + body)


ICNS_TYPES = {
    "icp4": 16,
    "icp5": 32,
    "ic11": 32,  # 16@2x
    "ic12": 64,  # 32@2x
    "ic07": 128,
    "ic13": 256,  # 128@2x
    "ic08": 256,
    "ic14": 512,  # 256@2x
    "ic09": 512,
    "ic10": 1024,  # 512@2x
}


def write_icns(pngs: dict[int, Path], out: Path) -> None:
    body = b""
    for kind, size in ICNS_TYPES.items():
        data = pngs[size].read_bytes()
        body += kind.encode("ascii") + struct.pack(">I", 8 + len(data)) + data
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(b"icns" + struct.pack(">I", 8 + len(body)) + body)


def main() -> None:
    if shutil.which("resvg") is None:
        sys.exit("resvg not found on PATH")

    sources = {
        "notelet-mark.svg": svg(mark_color(), MARK_VIEWBOX, 512),
        "notelet-mark-mono.svg": svg(mark_mono(), MARK_VIEWBOX, 512),
        "notelet-mark-mono-small.svg": svg(mark_mono(), "11 11 78 78", 18),
        "notelet-app-macos.svg": macos_icon(),
        "notelet-avatar.svg": avatar(),
        "notelet-logo.svg": lockup(INK),
        "notelet-logo-dark.svg": lockup(INK_ON_DARK),
    }
    for name, text in sources.items():
        (BRAND / name).write_text(text, encoding="utf-8", newline="\n")
    (BRAND / "notelet-mark-small.svg").unlink(missing_ok=True)

    mark = BRAND / "notelet-mark.svg"
    mono_small = BRAND / "notelet-mark-mono-small.svg"
    mac = BRAND / "notelet-app-macos.svg"

    with tempfile.TemporaryDirectory() as tmp:
        # 小尺寸按像素排版的位图，应用图标、托盘和通用 PNG 共用
        hinted = {}
        for size in HINTED_SIZES:
            src = Path(tmp) / f"hinted-{size}.svg"
            src.write_text(hinted_mark(size), encoding="utf-8")
            hinted[size] = Path(tmp) / f"hinted-{size}.png"
            render(src, hinted[size], size)

        # 通用 PNG（透明底，Windows 风格）
        png_dir = ICONS / "png"
        pngs = {}
        for size in (16, 20, 24, 30, 32, 36, 40, 48, 64, 96, 128, 256, 512, 1024):
            pngs[size] = png_dir / f"notelet-{size}.png"
            if size <= HINTED_MAX:
                pngs[size].parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(hinted[size], pngs[size])
            else:
                render(mark, pngs[size], size)

        # Windows 应用图标：带上 30 / 36，125% 与 150% 缩放下任务栏不用再缩放别的尺寸
        write_ico(
            {s: pngs[s] for s in (16, 20, 24, 30, 32, 36, 40, 48, 64, 96, 256)},
            ICONS / "windows" / "notelet.ico",
        )

        # Windows 托盘：系统按 DPI 取 16–32 的小图标
        write_ico({s: hinted[s] for s in (16, 20, 24, 30, 32, 36, 40, 48)}, ICONS / "windows" / "notelet-tray.ico")

    # macOS 应用图标
    mac_pngs = {}
    with tempfile.TemporaryDirectory() as tmp:
        for size in sorted(set(ICNS_TYPES.values())):
            mac_pngs[size] = Path(tmp) / f"mac-{size}.png"
            render(mac, mac_pngs[size], size)
        write_icns(mac_pngs, ICONS / "macos" / "notelet.icns")
        shutil.copy(mac_pngs[1024], ICONS / "macos" / "notelet-1024.png")

    # macOS 菜单栏模板图：纯黑 + 透明，系统按深浅色自动着色；18pt 高
    render(mono_small, ICONS / "macos" / "trayTemplate.png", 18)
    render(mono_small, ICONS / "macos" / "trayTemplate@2x.png", 36)

    # GitHub 头像与 README 用的组合标
    render(BRAND / "notelet-avatar.svg", ICONS / "social" / "github-avatar.png", 512)
    for name in ("notelet-logo", "notelet-logo-dark"):
        logo = BRAND / f"{name}.svg"
        width = float(logo.read_text(encoding="utf-8").split('viewBox="0 0 ')[1].split()[0])
        render(logo, ICONS / "social" / f"{name}.png", round(width * 4), 72 * 4)

    print("done:", ICONS)


if __name__ == "__main__":
    main()
