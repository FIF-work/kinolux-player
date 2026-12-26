"""Generate a crisp, supersampled minimalist cinema-aperture icon for Kinolux Player."""

import math
import sys
from pathlib import Path

# Avoid UnicodeEncodeError on non-UTF-8 Windows consoles when printing paths with CJK characters.
for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        try:
            _stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass

try:
    from PIL import Image, ImageDraw
except ImportError:
    print(
        "缺少依赖 Pillow，请先安装：python -m pip install pillow",
        file=sys.stderr,
    )
    sys.exit(1)

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
ASSETS.mkdir(parents=True, exist_ok=True)

SIZE = 1024
cx, cy = SIZE // 2, SIZE // 2

# 1. Base matte obsidian squircle with soft vertical graphite sheen
pad = 56
radius = 236
bg = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
bg_draw = ImageDraw.Draw(bg)
for y in range(pad, SIZE - pad):
    t = (y - pad) / (SIZE - 2 * pad)
    r = int(34 - 18 * t)
    g = int(37 - 20 * t)
    b = int(45 - 22 * t)
    bg_draw.line([(pad, y), (SIZE - pad, y)], fill=(r, g, b, 255))

# Subtle ambient spotlight behind the lens
glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
gd = ImageDraw.Draw(glow)
for step in range(360, 0, -6):
    a = int(26 * ((1 - step / 360) ** 2.0))
    gd.ellipse([cx - step, cy - step - 36, cx + step, cy + step - 36], fill=(215, 224, 240, a))
bg = Image.alpha_composite(bg, glow)

# Mask into rounded square squircle
mask = Image.new("L", (SIZE, SIZE), 0)
ImageDraw.Draw(mask).rounded_rectangle(
    [pad, pad, SIZE - pad, SIZE - pad], radius=radius, fill=255
)
img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
img.paste(bg, (0, 0), mask)

# 2. Inner delicate specular border composited inside the squircle
rim = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
ImageDraw.Draw(rim).rounded_rectangle(
    [pad + 10, pad + 10, SIZE - pad - 10, SIZE - pad - 10],
    radius=radius - 8,
    outline=(255, 255, 255, 38),
    width=10,
)
img = Image.alpha_composite(img, rim)

# 3. Bold aperture emblem composited cleanly for sharp 16px-256px legibility
emblem = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
ed = ImageDraw.Draw(emblem)

outer_r = 286
ed.ellipse(
    [cx - outer_r, cy - outer_r, cx + outer_r, cy + outer_r],
    outline=(236, 238, 242, 72),
    width=22,
)

# Four angled aperture ticks
tick_in = outer_r - 20
tick_out = outer_r + 36
for angle_deg in (45, 135, 225, 315):
    rad = math.radians(angle_deg)
    x0 = cx + math.cos(rad) * tick_in
    y0 = cy + math.sin(rad) * tick_in
    x1 = cx + math.cos(rad) * tick_out
    y1 = cy + math.sin(rad) * tick_out
    ed.line([(x0, y0), (x1, y1)], fill=(236, 238, 242, 92), width=18)

# Solid inner lens ring + refined play triangle
inner_r = 186
ed.ellipse(
    [cx - inner_r, cy - inner_r, cx + inner_r, cy + inner_r],
    fill=(20, 22, 28, 255),
    outline=(238, 240, 244, 235),
    width=22,
)

tri_r = 104
tx = cx + 16
pts = [
    (tx - tri_r * 0.62, cy - tri_r * 0.86),
    (tx - tri_r * 0.62, cy + tri_r * 0.86),
    (tx + tri_r * 0.94, cy),
]
ed.polygon(pts, fill=(242, 244, 248, 255))

img = Image.alpha_composite(img, emblem)

# Save master 256 PNG
png256 = img.resize((256, 256), Image.Resampling.LANCZOS)
png256.save(ASSETS / "kinolux_256.png", format="PNG")

# Save multi-resolution Windows .ico
sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
img.save(ASSETS / "kinolux.ico", format="ICO", sizes=sizes)

# Save raw 64x64 RGBA bytes for zero-dependency ViewportBuilder::with_icon
rgba64 = img.resize((64, 64), Image.Resampling.LANCZOS).tobytes()
(ASSETS / "icon_64.rgba").write_bytes(rgba64)

# Write Windows resource script
(ASSETS / "kinolux.rc").write_text('1 ICON "kinolux.ico"\n1 24 "kinolux.manifest"\n', encoding="utf-8")

try:
    print("Generated icon assets in", str(ASSETS))
except UnicodeEncodeError:
    print("Generated icon assets in", str(ASSETS).encode("ascii", errors="replace").decode("ascii"))
