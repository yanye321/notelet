"""把字标 "Notelet" 用 Quicksand Bold 转成路径，写入 wordmark.json。

只在换字体或换字重时运行一次；build.py 只读结果，不依赖字体文件。

依赖：fonttools、uharfbuzz（pip install fonttools uharfbuzz）
用法：python wordmark.py <Quicksand[wght].ttf 路径>
"""

import json
import sys
from pathlib import Path

import uharfbuzz as hb
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

TEXT = "Notelet"
WEIGHT = 700
OUT = Path(__file__).with_name("wordmark.json")


def main(font_path: str) -> None:
    data = Path(font_path).read_bytes()
    font = TTFont(font_path)
    upem = font["head"].unitsPerEm
    cap_height = font["OS/2"].sCapHeight

    # 用 HarfBuzz 排版，拿到带字距调整的字形位置
    hb_font = hb.Font(hb.Face(data))
    hb_font.set_variations({"wght": WEIGHT})
    buf = hb.Buffer()
    buf.add_str(TEXT)
    buf.guess_segment_properties()
    hb.shape(hb_font, buf, {"kern": True, "liga": False})

    glyph_set = font.getGlyphSet(location={"wght": WEIGHT})
    order = font.getGlyphOrder()

    # 字体坐标 y 朝上，SVG 朝下：以基线为 y=0 翻转
    pen = SVGPathPen(glyph_set)
    x = 0
    for info, pos in zip(buf.glyph_infos, buf.glyph_positions):
        name = order[info.codepoint]
        glyph_set[name].draw(TransformPen(pen, (1, 0, 0, -1, x + pos.x_offset, -pos.y_offset)))
        x += pos.x_advance

    OUT.write_text(
        json.dumps(
            {
                "text": TEXT,
                "font": "Quicksand",
                "weight": WEIGHT,
                "units_per_em": upem,
                "cap_height": cap_height,
                "advance": x,
                "d": pen.getCommands(),
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"wrote {OUT} (advance={x}, cap_height={cap_height}, upem={upem})")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: python wordmark.py <Quicksand[wght].ttf>")
    main(sys.argv[1])
