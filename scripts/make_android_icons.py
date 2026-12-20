"""Generate Android launcher icons from assets/icon.png.

Usage: python scripts/make_android_icons.py
"""
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "assets" / "icon.png"
RES = ROOT / "android" / "app" / "src" / "main" / "res"

LEGACY = {
    "mdpi": 48,
    "hdpi": 72,
    "xhdpi": 96,
    "xxhdpi": 144,
    "xxxhdpi": 192,
}

# Adaptive icon foreground canvas is 108dp; the artwork sits inside the safe zone.
FOREGROUND = {
    "mdpi": 108,
    "hdpi": 162,
    "xhdpi": 216,
    "xxhdpi": 324,
    "xxxhdpi": 432,
}


def main() -> None:
    icon = Image.open(SRC).convert("RGBA")
    for density, size in LEGACY.items():
        out_dir = RES / f"mipmap-{density}"
        out_dir.mkdir(parents=True, exist_ok=True)
        icon.resize((size, size), Image.LANCZOS).save(out_dir / "ic_launcher.png", optimize=True)

        canvas_size = FOREGROUND[density]
        canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
        art_size = round(canvas_size * 0.62)
        art = icon.resize((art_size, art_size), Image.LANCZOS)
        offset = (canvas_size - art_size) // 2
        canvas.paste(art, (offset, offset), art)
        canvas.save(out_dir / "ic_launcher_foreground.png", optimize=True)
        print(f"mipmap-{density}: legacy {size}px, foreground {canvas_size}px")


if __name__ == "__main__":
    main()
