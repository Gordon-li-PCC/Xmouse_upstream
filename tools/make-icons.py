"""Optional artwork regeneration: python -m pip install Pillow; python tools/make-icons.py.

Builds use the committed assets and do not require Python or Pillow.
"""
from pathlib import Path
from PIL import Image

out = Path(__file__).resolve().parents[1] / "assets/branding"
image = Image.open(out / "logo-original.png").convert("RGBA")
art = image.crop(image.getbbox())
art.thumbnail((1840, 1840), Image.Resampling.LANCZOS)
canvas = Image.new("RGBA", (2000, 2000))
canvas.alpha_composite(art, ((2000 - art.width) // 2, (2000 - art.height) // 2))
canvas.save(out / "logo.png")
canvas.save(out / "app.ico", sizes=[(x, x) for x in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
small = canvas.resize((256, 256), Image.Resampling.LANCZOS)
small.save(out / "logo-256.png")
(out / "logo-256.rgba").write_bytes(small.tobytes())
