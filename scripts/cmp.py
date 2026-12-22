"""Side-by-side PNG: v1.3 HTML render (left) vs Rust render (right)."""
import sys
from PIL import Image, ImageDraw, ImageFont
left, right, out = sys.argv[1:4]
a = Image.open(left).convert("RGB"); b = Image.open(right).convert("RGB")
W = a.width + b.width + 40; H = max(a.height, b.height) + 70
c = Image.new("RGB", (W, H), (18, 19, 22)); c.paste(a, (0, 70)); c.paste(b, (a.width + 40, 70))
d = ImageDraw.Draw(c)
try:
    f = ImageFont.truetype("segoeui.ttf", 26)
except Exception:
    f = None
d.text((20, 20), "v1.3 C# / WebView2 (HTML)", fill=(210, 210, 215), font=f)
d.text((a.width + 60, 20), "FlashCal 2 Rust / Direct2D", fill=(210, 210, 215), font=f)
c.save(out)
