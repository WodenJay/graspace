"""Regenerate desktop assets: python -m pip install Pillow==12.2.0; python scripts/icons.py."""

from pathlib import Path

from PIL import Image, ImageDraw

ICONS = Path(__file__).resolve().parents[1] / "icons"

# Stray near-transparent pixels extend to the left edge. Center the visible tile.
source = Image.open(ICONS / "source.png")
bounds = source.getchannel("A").point(lambda a: 255 if a >= 128 else 0).getbbox()
tile = source.crop(bounds)
sizes = [(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)]
tile.resize((256, 256), Image.Resampling.LANCZOS).save(ICONS / "graspace.ico", sizes=sizes)
tile.resize((512, 512), Image.Resampling.LANCZOS).save(ICONS / "graspace.png")

# Keep the macOS tile within the standard 824 pt artwork area on a 1024 pt grid.
mac = Image.new("RGBA", (1024, 1024))
mac.paste(tile.resize((824, 824), Image.Resampling.LANCZOS), (100, 100))
mac.save(ICONS / "graspace.icns")

# Enlarge the folded G inside its dark backing so both gaps survive at 16 px.
mark = tile.convert("L").point(lambda v: 255 if v > 128 else 0).getbbox()
tray = tile.crop(mark).resize((26, 26), Image.Resampling.LANCZOS)
plate = Image.new("RGBA", (32, 32))
ImageDraw.Draw(plate).rounded_rectangle((0, 0, 31, 31), 6, tile.getpixel((100, 500)))
plate.paste(tray, (3, 3))
(ICONS / "tray.rgba").write_bytes(plate.tobytes())
