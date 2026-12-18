#!/usr/bin/env python3
"""Generate WoxiGreek-Regular.ttf for visually distinguishing Greek from Latin.

Builds a fixed-advance (0.632 em) upright Greek typeface that sits before Atkinson
Hyperlegible Mono / Next via CSS `unicode-range` so Greek letters stay visually
distinct from Latin in single- and multi-letter identifiers, without reserving text
color, underlines or dots:
- Base glyphs: Alegreya Medium (`wght=500`, v2.009, SIL OFL 1.1), a warm upright
  calligraphic serif whose wedge serifs and curved-arm Upsilon contrast cleanly with
  Atkinson's monoline sans.
- Omicron override: `Ο` (U+039F) and `ο` (U+03BF) spliced from Iosevka LGC
  (v1.1, SIL OFL 1.1), whose slanted calligraphic `Ο` and faceted `ο` separate
  omicron from Latin `O`/`o` and Atkinson's slashed `0`.
- Capital Digamma synthesis: Alegreya omits `Ϝ` (U+03DC), which otherwise falls
  through to Woxi Mono Fallback's sans glyph and looks like Latin `F`. We build
  `Ϝ` from Alegreya's `Γ` (U+0393) plus a calligraphic downward-curving lower arm
  so it matches the Greek serif family and stays distinct from `F`.
- Math-variant exclusion: Alegreya maps `ϑ` (U+03D1), `ϕ` (U+03D5), `ϖ`
  (U+03D6) and `ϰ` (U+03F0) to the exact same outlines as `θ`, `φ`, `π` and
  `κ`. Omitting them lets those distinct Wolfram Language symbols fall through to
  Woxi Mono Fallback, matching `ϒ` (U+03D2), `ϱ` (U+03F1) and `ϵ` (U+03F5),
  which Alegreya already omits.

Upstream sources:
- Alegreya[wght].ttf:
  https://github.com/google/fonts/raw/main/ofl/alegreya/Alegreya%5Bwght%5D.ttf
- IosevkaLGC-Regular.ttf:
  https://github.com/pok49/ioLGC/releases/download/v1.1/IosevkaLGC-Regular.ttf.zip

Requires `fonttools` (`pip install fonttools`).
"""

import argparse
import os
import unicodedata

from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# Exact cell advance of Atkinson Hyperlegible Mono and Woxi's box layout (MONO_ADVANCE).
TARGET_UPM = 1000
CELL_ADVANCE = 632
# Leave at least 28 units of sidebearing on each side (~0.8 px total gap between
# adjacent wide glyphs such as ΜΩ or ΑΛ at 14 px).
MAX_INK_WIDTH = 576

# Alegreya variable weight axis value (Medium matches Atkinson's stroke weight).
ALEGREYA_WEIGHT = 500
# Alegreya Medium sits slightly shorter than Atkinson (cap ~650 vs 668, x ~467 vs 496).
# Scale capitals and lowercase gently to align visually on the same baseline.
CAP_SCALE_Y = 1.03
LOWER_SCALE_Y = 1.055

# Iosevka LGC Omicron overrides, scaled so Ο (native top 736) matches Atkinson O (680)
# and ο (native top 528) matches Atkinson o (507) / Alegreya lowercase (~493).
IOLGC_OVERRIDES: dict[int, tuple[float, float]] = {
    0x039F: (1.08, 680 / 736),  # Ο GREEK CAPITAL LETTER OMICRON
    0x03BF: (1.18, 498 / 528),  # ο GREEK SMALL LETTER OMICRON
}

# Alegreya duplicates the base outlines for these math-variant codepoints. Leave them
# out so Wolfram's distinct symbols fall through to Woxi Mono Fallback.
EXCLUDED_DUPLICATES = {0x03D1, 0x03D5, 0x03D6, 0x03F0}

# Vertical metrics copied from AtkinsonHyperlegibleMono-Regular.ttf (UPM 1000) so
# mixing Greek into Latin never shifts line height or baseline.
ASCENT = 984
DESCENT = -316
WIN_ASCENT = 996
WIN_DESCENT = 411
CAP_HEIGHT = 668
X_HEIGHT = 496

COPYRIGHT = (
    "Copyright 2011 The Alegreya Project Authors "
    "(https://github.com/huertatipografica/Alegreya). "
    "Omicron glyphs (U+039F, U+03BF): Copyright 2015-2026 Renzhi Li; "
    "Copyright (c) 2026 Sergei Pokrovsky (Iosevka LGC)."
)
LICENSE_TEXT = (
    "This Font Software is licensed under the SIL Open Font License, Version 1.1. "
    "This license is available with a FAQ at: http://scripts.sil.org/OFL"
)
LICENSE_URL = "http://scripts.sil.org/OFL"

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_OUTPUT = os.path.join(ROOT, "app", "src", "main", "assets", "www", "fonts", "WoxiGreek-Regular.ttf")


def target_unicodes() -> list[int]:
    codepoints = [*range(0x0370, 0x0400), *range(0x1F00, 0x2000)]
    return [cp for cp in codepoints if cp not in EXCLUDED_DUPLICATES]


def is_uppercase_glyph(codepoints: set[int]) -> bool:
    return any(unicodedata.category(chr(cp)) in ("Lu", "Lt") for cp in codepoints)


def transform_glyph(glyph_set, name: str, sx: float, sy: float):
    """Decompose, scale and horizontally center a glyph by its ink bounding box."""
    # Decompose composite glyphs (e.g. Alegreya's Alpha -> Latin A) into raw outlines
    # so scaling a component and its parent never double-transforms the coordinates.
    recorded = DecomposingRecordingPen(glyph_set)
    glyph_set[name].draw(recorded)

    probe = TTGlyphPen(None)
    recorded.replay(probe)
    raw = probe.glyph()
    raw.recalcBounds(None)
    if raw.numberOfContours == 0:
        return raw, 0

    ink_w = raw.xMax - raw.xMin
    eff_sx = sx
    if ink_w > 0 and ink_w * eff_sx > MAX_INK_WIDTH:
        eff_sx = MAX_INK_WIDTH / ink_w
    tx = CELL_ADVANCE / 2 - eff_sx * (raw.xMin + raw.xMax) / 2

    pen = TTGlyphPen(None)
    recorded.replay(TransformPen(pen, (eff_sx, 0, 0, sy, tx, 0)))
    glyph = pen.glyph()
    glyph.recalcBounds(None)
    return glyph, glyph.xMin


def add_capital_digamma(font: TTFont) -> None:
    """Synthesize `Ϝ` (U+03DC) from Alegreya's `Γ` plus a curved calligraphic lower arm."""
    cmap = font.getBestCmap()
    if 0x0393 not in cmap:
        raise SystemExit("missing U+0393 (Gamma) in Woxi Greek")
    gamma_name = cmap[0x0393]
    pen = TTGlyphPen(None)
    font.getGlyphSet()[gamma_name].draw(pen)
    # Clockwise contour overlapping the vertical stem interior (x=165..272) at y=324..386,
    # sweeping rightward and curving downward into an Alegreya-angled terminal.
    pen.moveTo((220, 386))
    pen.qCurveTo((348, 390), (434, 372), (470, 326))
    pen.qCurveTo((490, 300), (488, 258), (480, 226))
    pen.lineTo((424, 222))
    pen.qCurveTo((430, 260), (414, 290), (382, 310))
    pen.qCurveTo((340, 328), (220, 324))
    pen.closePath()
    glyph = pen.glyph()
    glyph.recalcBounds(None)
    dst_name = "uni03DC"
    if dst_name not in font["glyf"]:
        font.setGlyphOrder(font.getGlyphOrder() + [dst_name])
    font["glyf"][dst_name] = glyph
    font["hmtx"][dst_name] = (CELL_ADVANCE, glyph.xMin)
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap[0x03DC] = dst_name


def rewrite_names(font: TTFont, alegreya_version: str) -> None:
    name_table = font["name"]
    replacements = {
        0: COPYRIGHT,
        1: "Woxi Greek",
        2: "Regular",
        3: f"Woxi Greek: Alegreya Medium ({alegreya_version}) + Iosevka LGC Omicron",
        4: "Woxi Greek",
        5: "Version 1.000",
        6: "WoxiGreek-Regular",
        13: LICENSE_TEXT,
        14: LICENSE_URL,
        16: "Woxi Greek",
        17: "Regular",
    }
    # Remove any records referencing upstream family/designer URLs or duplicate IDs
    # that we are replacing, keeping standard Windows Unicode BMP + Mac Roman records.
    kept = [rec for rec in name_table.names if rec.nameID not in replacements and rec.nameID not in (18, 21, 22)]
    name_table.names = kept
    for name_id, value in replacements.items():
        name_table.setName(value, name_id, 3, 1, 0x0409)


def build_font(alegreya_path: str, iolgc_path: str, output_path: str) -> None:
    font = TTFont(alegreya_path)
    alegreya_version = ""
    ver_rec = font["name"].getName(5, 3, 1, 0x0409)
    if ver_rec is not None:
        alegreya_version = ver_rec.toUnicode().strip()

    if "fvar" in font:
        font = instantiateVariableFont(font, {"wght": ALEGREYA_WEIGHT})

    options = Options()
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.layout_features = []
    options.hinting = False
    options.desubroutinize = True
    subsetter = Subsetter(options=options)
    subsetter.populate(unicodes=target_unicodes())
    subsetter.subset(font)

    upm = font["head"].unitsPerEm
    upm_scale = TARGET_UPM / upm
    font["head"].unitsPerEm = TARGET_UPM

    cmap = font.getBestCmap()
    reverse_cmap: dict[str, set[int]] = {}
    for cp, gname in cmap.items():
        reverse_cmap.setdefault(gname, set()).add(cp)

    glyph_set = font.getGlyphSet()
    glyf = font["glyf"]
    hmtx = font["hmtx"]

    kept_order = [g for g in font.getGlyphOrder() if g == ".notdef" or g in reverse_cmap]
    rebuilt: dict[str, tuple[object, int]] = {}
    for gname in kept_order:
        cps = reverse_cmap.get(gname, set())
        if gname == ".notdef":
            sy = upm_scale
        elif is_uppercase_glyph(cps):
            sy = CAP_SCALE_Y * upm_scale
        else:
            sy = LOWER_SCALE_Y * upm_scale
        rebuilt[gname] = transform_glyph(glyph_set, gname, sy, sy)

    # Drop now-unreferenced component glyphs (e.g. unmapped Latin A/B/I/M, combining marks).
    dropped = [g for g in font.getGlyphOrder() if g not in rebuilt]
    for gname in dropped:
        del glyf[gname]
        del hmtx.metrics[gname]
    font.setGlyphOrder(kept_order)

    for gname, (glyph, lsb) in rebuilt.items():
        glyf[gname] = glyph
        hmtx[gname] = (CELL_ADVANCE, lsb)

    # Splice Ο and ο from Iosevka LGC (giving each its own glyph if shared).
    iolgc = TTFont(iolgc_path)
    io_scale = TARGET_UPM / iolgc["head"].unitsPerEm
    io_cmap = iolgc.getBestCmap()
    io_glyph_set = iolgc.getGlyphSet()
    for cp, (sx, sy) in IOLGC_OVERRIDES.items():
        if cp not in io_cmap:
            raise SystemExit(f"missing U+{cp:04X} in {iolgc_path}")
        if cp not in cmap:
            raise SystemExit(f"missing U+{cp:04X} in {alegreya_path}")
        src_name = io_cmap[cp]
        dst_name = cmap[cp]
        if len(reverse_cmap.get(dst_name, set())) > 1:
            dst_name = f"uni{cp:04X}.iolgc"
            font.setGlyphOrder(font.getGlyphOrder() + [dst_name])
            for table in font["cmap"].tables:
                if table.isUnicode() and cp in table.cmap:
                    table.cmap[cp] = dst_name
        glyph, lsb = transform_glyph(io_glyph_set, src_name, sx * io_scale, sy * io_scale)
        glyf[dst_name] = glyph
        hmtx[dst_name] = (CELL_ADVANCE, lsb)

    add_capital_digamma(font)

    # Check vertical bounds across all glyphs so none clip against winAscent/winDescent.
    max_y = max((glyf[g].yMax for g in font.getGlyphOrder() if glyf[g].numberOfContours), default=0)
    min_y = min((glyf[g].yMin for g in font.getGlyphOrder() if glyf[g].numberOfContours), default=0)
    win_ascent = max(WIN_ASCENT, max_y)
    win_descent = max(WIN_DESCENT, -min_y)

    # Match Atkinson Hyperlegible Mono's line metrics and declare an upright fixed face.
    hhea = font["hhea"]
    hhea.ascent = ASCENT
    hhea.descent = DESCENT
    hhea.lineGap = 0

    os2 = font["OS/2"]
    os2.sTypoAscender = ASCENT
    os2.sTypoDescender = DESCENT
    os2.sTypoLineGap = 0
    os2.usWinAscent = win_ascent
    os2.usWinDescent = win_descent
    os2.sCapHeight = CAP_HEIGHT
    os2.sxHeight = X_HEIGHT
    os2.usWeightClass = 400
    # Clear italic/bold/oblique bits. Set REGULAR | USE_TYPO_METRICS.
    os2.fsSelection = (os2.fsSelection & ~0x0221) | 0x00C0

    font["head"].macStyle = 0
    font["post"].isFixedPitch = 1
    font["post"].italicAngle = 0

    for stale in (
        "DSIG",
        "GDEF",
        "GPOS",
        "GSUB",
        "BASE",
        "STAT",
        "fpgm",
        "prep",
        "cvt ",
        "hdmx",
        "LTSH",
        "VDMX",
        "gasp",
    ):
        if stale in font:
            del font[stale]

    rewrite_names(font, alegreya_version or "unknown")

    os.makedirs(os.path.dirname(os.path.abspath(output_path)), exist_ok=True)
    font.save(output_path)
    print(
        f"wrote {output_path}: {os.path.getsize(output_path)} bytes, "
        f"{len(font.getGlyphOrder())} glyphs, y=[{min_y}, {max_y}], "
        f"win=[-{win_descent}, {win_ascent}]"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--alegreya", required=True, help="Path to Alegreya[wght].ttf (variable TTF)")
    parser.add_argument("--iolgc", required=True, help="Path to IosevkaLGC-Regular.ttf")
    parser.add_argument("--output", default=DEFAULT_OUTPUT, help=f"Output TTF path (default: {DEFAULT_OUTPUT})")
    args = parser.parse_args()
    build_font(args.alegreya, args.iolgc, args.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
