"""Generate the Audio Auxilary app + web icons.

Run with: python scripts/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
WEB = ROOT / "src" / "web"

SIZE = 1024


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(len(a)))


def make_icon() -> Image.Image:
    # Diagonal gradient: electric violet -> azure -> aqua.
    stops = [
        (0.0, (124, 92, 255)),
        (0.55, (56, 140, 255)),
        (1.0, (34, 222, 242)),
    ]
    grad = Image.new("RGBA", (SIZE, SIZE))
    gp = grad.load()
    c0, c1 = (24, 34, 76), (7, 12, 32)
    for y in range(SIZE):
        for x in range(SIZE):
            t = (x + y) / (2 * (SIZE - 1))
            if t <= stops[1][0]:
                k = t / stops[1][0]
                col = lerp(stops[0][1], stops[1][1], k)
            else:
                k = (t - stops[1][0]) / (1 - stops[1][0])
                col = lerp(stops[1][1], stops[2][1], k)
            gp[x, y] = (*col, 255)

    # Rounded-square mask.
    mask = Image.new("L", (SIZE, SIZE), 0)
    md = ImageDraw.Draw(mask)
    pad = 44
    md.rounded_rectangle([pad, pad, SIZE - pad, SIZE - pad], radius=232, fill=255)

    icon = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    icon.paste(grad, (0, 0), mask)

    # Soft top-left highlight.
    hi = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    hd = ImageDraw.Draw(hi)
    hd.ellipse([-260, -420, 820, 520], fill=(255, 255, 255, 72))
    hi = hi.filter(ImageFilter.GaussianBlur(90))
    icon = Image.alpha_composite(icon, Image.composite(hi, Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0)), mask))

    # Dark glass disc behind the waveform.
    glass = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glass)
    gd.ellipse([162, 162, SIZE - 162, SIZE - 162], fill=(8, 15, 44, 92))
    glass = glass.filter(ImageFilter.GaussianBlur(2))
    icon = Image.alpha_composite(icon, Image.composite(glass, Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0)), mask))

    # Waveform bars (heights tuned to feel like a friendly sound pulse).
    bars = [0.24, 0.44, 0.66, 0.86, 0.62, 0.38, 0.22]
    bar_w = 66
    gap = 44
    total_w = len(bars) * bar_w + (len(bars) - 1) * gap
    start_x = (SIZE - total_w) / 2
    shadow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    bars_layer = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    bd = ImageDraw.Draw(bars_layer)
    for i, h in enumerate(bars):
        bar_h = h * 500
        x0 = start_x + i * (bar_w + gap)
        y0 = (SIZE - bar_h) / 2
        rect = [x0, y0, x0 + bar_w, y0 + bar_h]
        sd.rounded_rectangle([rect[0], rect[1] + 14, rect[2], rect[3] + 22], radius=bar_w / 2, fill=(8, 16, 52, 120))
        bd.rounded_rectangle(rect, radius=bar_w / 2, fill=(255, 255, 255, 255))

    shadow = shadow.filter(ImageFilter.GaussianBlur(18))
    icon = Image.alpha_composite(icon, shadow)
    icon = Image.alpha_composite(icon, bars_layer)

    # Slight crisp inner rim.
    rim = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    rd = ImageDraw.Draw(rim)
    rd.rounded_rectangle([pad, pad, SIZE - pad, SIZE - pad], radius=232, outline=(255, 255, 255, 64), width=10)
    icon = Image.alpha_composite(icon, rim)
    return icon


def main():
    ASSETS.mkdir(exist_ok=True)
    WEB.mkdir(parents=True, exist_ok=True)
    icon = make_icon()
    master = icon.resize((256, 256), Image.LANCZOS)
    master.save(ASSETS / "icon.png")
    master.save(WEB / "icon-256.png")
    for size in (192, 180, 128, 64, 48, 32, 16):
        icon.resize((size, size), Image.LANCZOS).save(ASSETS / f"icon-{size}.png")
    icon.resize((192, 192), Image.LANCZOS).save(WEB / "icon-192.png")
    icon.resize((180, 180), Image.LANCZOS).save(WEB / "apple-touch-icon.png")
    icon.resize((32, 32), Image.LANCZOS).save(WEB / "favicon-32.png")
    icon.resize((64, 64), Image.LANCZOS).save(WEB / "favicon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64)])
    icon.save(ASSETS / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    # Raw RGBA for embedding in the desktop UI / window icon (128px).
    rgba = icon.resize((128, 128), Image.LANCZOS).tobytes()
    (ASSETS / "icon-128.rgba").write_bytes(rgba)
    print("icons written")


if __name__ == "__main__":
    main()
