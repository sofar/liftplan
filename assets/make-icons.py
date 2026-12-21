#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make the Liftplan icons from a weaving draft.

The icon is a houndstooth. The draft is a 2/2 twill on 4 shafts, with
straight threading and straight treadling. Both the warp and the weft repeat
4 dark threads, then 4 light threads. That color order turns the twill into
the familiar houndstooth "teeth".

The script writes these files into its own folder:

    liftplan.svg        the master image, also installed as the scalable icon
    icon-<N>.png        PNG copies in several sizes (needs inkscape)
    icon.ico            the Windows icon, with several sizes inside (needs Pillow)
    icon.icns           the macOS icon, with several sizes inside (needs Pillow)

Usage: python3 assets/make-icons.py
"""

import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

CELLS = 12            # drawdown cells per side (one and a half repeats)
OFFSET = 2            # first thread shown, so the teeth sit well in the tile
SIZE = 256            # SVG canvas
MARGIN = 16           # transparent border around the tile
RADIUS = 36           # tile corner radius
BORDER = 8            # dark rim, so the tile keeps its shape on light backgrounds

DARK = "#3b2a20"      # dark brown
LIGHT = "#e6f2ef"     # off-white with a slight cyan tint

PNG_SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]


def colour(end, pick):
    """Return the color of the cell where warp end `end` crosses weft pick
    `pick`. Both count from 0."""
    # 2/2 twill: on pick p, the warp is on top for ends p and p+1 (mod 4).
    warp_on_top = (end % 4 - pick % 4) % 4 < 2
    # 4 dark threads, then 4 light threads, in both directions.
    warp = DARK if end % 8 < 4 else LIGHT
    weft = DARK if pick % 8 < 4 else LIGHT
    return warp if warp_on_top else weft


def svg():
    inner = SIZE - 2 * MARGIN
    cell = inner / CELLS
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" '
        f'viewBox="0 0 {SIZE} {SIZE}">',
        "<defs>",
        f'<clipPath id="tile"><rect x="{MARGIN}" y="{MARGIN}" width="{inner}" '
        f'height="{inner}" rx="{RADIUS}"/></clipPath>',
        "</defs>",
        '<g clip-path="url(#tile)">',
        f'<rect x="{MARGIN}" y="{MARGIN}" width="{inner}" height="{inner}" fill="{DARK}"/>',
    ]
    # Draw all light cells as one path. Separate shapes would leave thin seams
    # between neighbors after anti-aliasing. One path fills as a single shape.
    squares = []
    for pick in range(CELLS):
        for end in range(CELLS):
            if colour(end + OFFSET, pick + OFFSET) == LIGHT:
                # End 1 is on the right, the same way the app draws the warp.
                x = MARGIN + (CELLS - 1 - end) * cell
                y = MARGIN + pick * cell
                squares.append(f"M{x:.2f},{y:.2f}h{cell:.2f}v{cell:.2f}h{-cell:.2f}z")
    out.append(f'<path fill="{LIGHT}" d="{"".join(squares)}"/>')
    # The rim is a stroke on the tile's own outline. The clip cuts away the
    # outer half, so BORDER units of it show inside the tile.
    out.append(
        f'<rect x="{MARGIN}" y="{MARGIN}" width="{inner}" height="{inner}" '
        f'rx="{RADIUS}" fill="none" stroke="{DARK}" stroke-width="{2 * BORDER}"/>'
    )
    out += ["</g>", "</svg>", ""]
    return "\n".join(out)


def main():
    master = HERE / "liftplan.svg"
    master.write_text(svg())
    print(f"wrote {master}")

    for n in PNG_SIZES:
        png = HERE / f"icon-{n}.png"
        subprocess.run(
            ["inkscape", str(master), "--export-type=png",
             f"--export-filename={png}", f"--export-width={n}", f"--export-height={n}"],
            check=True, capture_output=True,
        )
        print(f"wrote {png}")

    try:
        from PIL import Image
    except ImportError:
        sys.exit("Pillow not installed: skipping icon.ico and icon.icns")
    big = Image.open(HERE / "icon-256.png")
    ico = HERE / "icon.ico"
    big.save(ico, sizes=[(n, n) for n in ICO_SIZES])
    print(f"wrote {ico}")
    # Pillow builds the smaller sizes inside the .icns from the big image.
    icns = HERE / "icon.icns"
    Image.open(HERE / "icon-512.png").save(icns)
    print(f"wrote {icns}")


if __name__ == "__main__":
    main()
