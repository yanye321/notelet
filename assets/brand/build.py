"""Notelet 品牌资源生成脚本：由几何参数生成全部 SVG 母版，再导出 PNG、ICO、ICNS。

依赖：Python 3.10+ 标准库，以及 PATH 上的 resvg（https://github.com/linebender/resvg）。
用法：python assets/brand/build.py

字标路径来自 wordmark.json（由 wordmark.py 用 Quicksand Bold 生成），这里不读字体。
"""

import json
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

PAPER_FROM = "#6F98FF"  # 纸面渐变起点（左上）
PAPER_TO = "#8890FF"  # 纸面渐变终点（右下）
FLAP = "#D0D8FF"  # 翘角
TEXT_LINE = "#FFFFFF"  # 两行字
CURSOR = "#45D19A"  # 光标
INK = "#2D3142"  # 字标（浅底）
INK_ON_DARK = "#F2F4F8"  # 字标（深底）
MAC_TILE = "#FFFFFF"  # macOS 图标底板
AVATAR_BG = "#F3F6FF"  # GitHub 头像底色

CORNER = 16  # 翘角切边长度（纸边长 72）

# 独立图标（Windows 图标、透明底 PNG）的裁切：纸占画布 90%，与常见 Windows 应用图标的留白一致
MARK_VIEWBOX = "10 10 80 80"

# 小尺寸（≤24px）与托盘用的裁切：纸占满更多像素
SMALL_VIEWBOX = "11 11 78 78"
SMALL_MAX = 24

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


def macos_icon() -> str:
    """macOS 应用图标：1024 画布，按 Apple 网格留 100 边距，824 圆角方块底板。"""
    k = 6.4  # 纸边长 72 × 6.4 ≈ 461，约占底板 56%
    offset = 512 - 50 * k
    return svg(
        '<defs><filter id="shadow" x="-10%" y="-10%" width="120%" height="125%">'
        '<feDropShadow dx="0" dy="8" stdDeviation="12" flood-color="#1E2340" flood-opacity="0.18"/>'
        "</filter></defs>"
        f'<rect x="100" y="100" width="824" height="824" rx="185" fill="{MAC_TILE}" filter="url(#shadow)"/>'
        f'<g transform="translate({offset:g} {offset:g}) scale({k:g})">{mark_color()}</g>',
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
        "notelet-mark-small.svg": svg(mark_color(), SMALL_VIEWBOX, 24),
        "notelet-mark-mono.svg": svg(mark_mono(), MARK_VIEWBOX, 512),
        "notelet-mark-mono-small.svg": svg(mark_mono(), SMALL_VIEWBOX, 18),
        "notelet-app-macos.svg": macos_icon(),
        "notelet-avatar.svg": avatar(),
        "notelet-logo.svg": lockup(INK),
        "notelet-logo-dark.svg": lockup(INK_ON_DARK),
    }
    for name, text in sources.items():
        (BRAND / name).write_text(text, encoding="utf-8", newline="\n")

    mark, small = BRAND / "notelet-mark.svg", BRAND / "notelet-mark-small.svg"
    mono_small = BRAND / "notelet-mark-mono-small.svg"
    mac = BRAND / "notelet-app-macos.svg"

    # 通用 PNG（透明底，Windows 风格）
    png_dir = ICONS / "png"
    pngs = {}
    for size in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024):
        pngs[size] = png_dir / f"notelet-{size}.png"
        render(small if size <= SMALL_MAX else mark, pngs[size], size)

    # Windows 应用图标
    write_ico({s: pngs[s] for s in (16, 20, 24, 32, 40, 48, 64, 96, 256)}, ICONS / "windows" / "notelet.ico")

    # Windows 托盘：始终用小尺寸裁切，让纸占满托盘格
    with tempfile.TemporaryDirectory() as tmp:
        tray = {}
        for size in (16, 20, 24, 32, 40, 48):
            tray[size] = Path(tmp) / f"tray-{size}.png"
            render(small, tray[size], size)
        write_ico(tray, ICONS / "windows" / "notelet-tray.ico")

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
