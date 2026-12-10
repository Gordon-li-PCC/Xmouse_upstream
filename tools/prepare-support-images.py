"""Rebuild embedded QR assets from the maintainer-supplied original images."""
from pathlib import Path

from PIL import Image

assets = Path(__file__).resolve().parents[1] / "assets" / "support"
for name, box in [
    ("wechat", (282, 356, 818, 892)),
    ("alipay", (166, 562, 914, 1310)),
]:
    with Image.open(assets / f"{name}-original.jpg") as image:
        qr = image.crop(box).convert("RGBA").resize((512, 512), Image.Resampling.NEAREST)
    qr.save(assets / f"{name}-qr.png")
    (assets / f"{name}-qr.rgba").write_bytes(qr.tobytes())
