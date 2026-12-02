"""Print palette and frame for the study's standalone SVG plates."""
from xml.sax.saxutils import escape

FONT = "Arial, Helvetica, sans-serif"
INK_TITLE = "#161812"
INK_BODY = "#343930"
INK_MUTED = "#555d50"
SLATE = "#50594b"
SLATE_LIGHT = "#ecefe6"
SURFACE = "#f5f6f1"
BORDER = "#cbd0c3"
GRID = "#dce0d5"
AXIS = "#919789"
ACCENT = "#d2f344"
GREEN = "#436014"
GREEN_LIGHT = "#e3efbb"
GREEN_SOFT = "#f0f5e5"
GREEN_BORDER = "#95ae63"
BLUE = "#125c83"
BLUE_DARK = "#16465e"
BLUE_LIGHT = "#d5e8f0"
BLUE_SOFT = "#eaf2f5"
BLUE_BORDER = "#8aafbf"
AMBER = "#a23c13"
AMBER_DARK = "#7c3012"
AMBER_LIGHT = "#f5dfce"
AMBER_SOFT = "#faf0e9"
AMBER_BORDER = "#d5a387"
PLUM = "#66546e"
PLUM_LIGHT = "#eae3ec"
PLUM_SOFT = "#f2eef3"
PLUM_BORDER = "#b6a8be"


def svg_open(width: int, height: int, title: str, desc: str) -> list[str]:
    return [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
        f'<title id="title">{escape(title)}</title>',
        f'<desc id="desc">{escape(desc)}</desc>',
        f'<rect width="{width}" height="{height}" fill="#fff"/>',
        f'<path d="M0 2H{width}" stroke="{INK_TITLE}" stroke-width="4"/>',
        f'<path d="M0 2H104" stroke="{ACCENT}" stroke-width="4"/>',
        f'<g font-family="{FONT}" font-variant-numeric="tabular-nums">',
    ]
