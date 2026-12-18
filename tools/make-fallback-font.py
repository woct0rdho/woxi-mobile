#!/usr/bin/env python3
"""Generate WoxiMonoFallback.ttf from DejaVu Sans Mono and DejaVu Sans.

Builds a fixed-advance (1233/2048 = 0.602 em) fallback monospace face covering the
symbols and scripts Atkinson Hyperlegible Mono omits (arrows, math operators,
brackets, archaic Greek, Greek math variants, and letterlike symbols):
- Base subset: DejaVu Sans Mono (e.g. Matplotlib's bundled copy), renamed to
  `Woxi Mono Fallback` as the Bitstream Vera license requires for modified faces.
- Composed delayed rule `⧴` (U+29F4) from the subset's colon and compressed arrow.
- Part brackets `〚`/`〛` (U+301A/U+301B) mapped onto `⟦`/`⟧` (U+27E6/U+27E7).
- Letterlike splices from DejaVu Sans (same family, metrics, and license):
  `ℑ` (U+2111), `ℓ` (U+2113), `℘` (U+2118), `ℜ` (U+211C), `℧` (U+2127),
  `ℵ` (U+2135), `ℶ` (U+2136), `ℷ` (U+2137), `ℸ` (U+2138).

Requires `fonttools` (and optionally `matplotlib` for default source paths).
"""

import argparse
import os

from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

# Fixed advance of DejaVu Sans Mono at UPM 2048 (0.602 em, slightly narrower than
# Atkinson Hyperlegible Mono's 0.632 em cell so fallback runs never collide).
CELL_ADVANCE = 1233
# Leave ~50 units of sidebearing on each side (~0.35 px at 14 px) for spliced glyphs.
MAX_INK_WIDTH = 1130

MONO_UNICODES = [
    *range(0x20, 0x7F),
    *range(0xA0, 0x100),
    *range(0x370, 0x400),
    *range(0x2000, 0x2070),
    *range(0x2100, 0x2150),
    *range(0x2190, 0x2200),
    *range(0x2200, 0x2300),
    *range(0x2300, 0x2400),
    *range(0x27C0, 0x27F0),
    # Geometric/misc/cross glyphs substituted by Woxi's private-use glyph map.
    0x25A1,  # □
    0x25CF,  # ●
    0x2641,  # ♁
    0x26A0,  # ⚠
    0x2A2F,  # ⨯
]

# Letterlike symbols omitted from DejaVu Sans Mono, spliced from DejaVu Sans.
SANS_SPLICES = [
    0x2111,  # ℑ GothicCapitalI
    0x2113,  # ℓ ScriptL
    0x2118,  # ℘ WeierstrassP
    0x211C,  # ℜ GothicCapitalR
    0x2127,  # ℧ Mho
    0x2135,  # ℵ Aleph
    0x2136,  # ℶ Bet
    0x2137,  # ℷ Gimel
    0x2138,  # ℸ Dalet
]

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_OUTPUT = os.path.join(
    ROOT, "app", "src", "main", "assets", "www", "fonts", "WoxiMonoFallback.ttf"
)


def default_matplotlib_font(filename: str) -> str:
    import matplotlib

    return os.path.join(matplotlib.get_data_path(), "fonts", "ttf", filename)


def map_codepoint(font: TTFont, cp: int, glyph_name: str) -> None:
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap[cp] = glyph_name


def rewrite_names(font: TTFont) -> None:
    name_table = font["name"]
    replacements = {
        1: "Woxi Mono Fallback",
        3: "Woxi Mono Fallback; subset of DejaVu Sans Mono and DejaVu Sans",
        4: "Woxi Mono Fallback",
        6: "WoxiMonoFallback-Regular",
    }
    drop_ids = set(replacements) | {16, 17, 18, 21, 22}
    name_table.names = [rec for rec in name_table.names if rec.nameID not in drop_ids]
    for name_id, value in replacements.items():
        name_table.setName(value, name_id, 3, 1, 0x0409)


def add_delayed_rule(font: TTFont) -> None:
    glyph_set = font.getGlyphSet()
    pen = TTGlyphPen(glyph_set)
    glyph_set["colon"].draw(TransformPen(pen, (1.0, 0.0, 0.0, 1.0, -430.0, 0.0)))
    glyph_set["arrowright"].draw(TransformPen(pen, (0.8, 0.0, 0.0, 0.9, 290.0, 40.0)))
    glyph = pen.glyph()
    glyph.recalcBounds(font["glyf"])
    font.setGlyphOrder(font.getGlyphOrder() + ["uni29F4"])
    font["glyf"]["uni29F4"] = glyph
    font["hmtx"]["uni29F4"] = (CELL_ADVANCE, glyph.xMin)
    map_codepoint(font, 0x29F4, "uni29F4")


def splice_from_sans(font: TTFont, sans_path: str) -> None:
    sans = TTFont(sans_path)
    if sans["head"].unitsPerEm != font["head"].unitsPerEm:
        raise SystemExit(
            f"UPM mismatch: {sans['head'].unitsPerEm} vs {font['head'].unitsPerEm}"
        )
    sans_cmap = sans.getBestCmap()
    sans_glyph_set = sans.getGlyphSet()
    glyf = font["glyf"]
    hmtx = font["hmtx"]

    for cp in SANS_SPLICES:
        if cp not in sans_cmap:
            raise SystemExit(f"missing U+{cp:04X} in {sans_path}")
        src_name = sans_cmap[cp]
        recorded = DecomposingRecordingPen(sans_glyph_set)
        sans_glyph_set[src_name].draw(recorded)

        probe = TTGlyphPen(None)
        recorded.replay(probe)
        raw = probe.glyph()
        raw.recalcBounds(None)
        ink_w = raw.xMax - raw.xMin
        sx = min(1.0, MAX_INK_WIDTH / ink_w) if ink_w > 0 else 1.0
        tx = CELL_ADVANCE / 2 - sx * (raw.xMin + raw.xMax) / 2

        pen = TTGlyphPen(None)
        recorded.replay(TransformPen(pen, (sx, 0, 0, 1.0, tx, 0)))
        glyph = pen.glyph()
        glyph.recalcBounds(None)

        dst_name = f"uni{cp:04X}"
        if dst_name not in glyf:
            font.setGlyphOrder(font.getGlyphOrder() + [dst_name])
        glyf[dst_name] = glyph
        hmtx[dst_name] = (CELL_ADVANCE, glyph.xMin)
        map_codepoint(font, cp, dst_name)


def build_font(mono_path: str, sans_path: str, output_path: str) -> None:
    font = TTFont(mono_path)
    options = Options()
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.layout_features = []
    subsetter = Subsetter(options=options)
    subsetter.populate(unicodes=MONO_UNICODES)
    subsetter.subset(font)

    rewrite_names(font)
    add_delayed_rule(font)
    # Map Part brackets onto the mathematical double brackets the subset already carries.
    map_codepoint(font, 0x301A, "uni27E6")
    map_codepoint(font, 0x301B, "uni27E7")
    splice_from_sans(font, sans_path)

    os.makedirs(os.path.dirname(os.path.abspath(output_path)), exist_ok=True)
    font.save(output_path)
    print(
        f"wrote {output_path}: {os.path.getsize(output_path)} bytes, "
        f"{len(font.getGlyphOrder())} glyphs, {len(font.getBestCmap())} codepoints"
    )


def main() -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "--mono",
        help="Path to DejaVuSansMono.ttf (default: Matplotlib's bundled copy)",
    )
    parser.add_argument(
        "--sans",
        help="Path to DejaVuSans.ttf (default: Matplotlib's bundled copy)",
    )
    parser.add_argument(
        "--output",
        default=DEFAULT_OUTPUT,
        help=f"Output TTF path (default: {DEFAULT_OUTPUT})",
    )
    args = parser.parse_args()
    mono_path = args.mono or default_matplotlib_font("DejaVuSansMono.ttf")
    sans_path = args.sans or default_matplotlib_font("DejaVuSans.ttf")
    build_font(mono_path, sans_path, args.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
