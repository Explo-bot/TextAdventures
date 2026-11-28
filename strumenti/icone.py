"""Ricava le icone del bot da avventure.png (richiede Pillow).

Uso, dalla radice del progetto: python strumenti/icone.py

- icone/bot-telegram.jpg   640x640, foto del profilo del bot (BotFather)
- icone/avventura-N.png    N x N con angoli trasparenti (lanciatori e pagine)
"""
from pathlib import Path

from PIL import Image, ImageDraw

radice = Path(__file__).resolve().parent.parent
immagine = Image.open(radice / "avventure.png").convert("RGB")

# Il disegno è un cerchio con il bordo color crema su fondo nero: si ritaglia
# il quadrato che lo contiene, così l'icona risulta centrata.
r, g, b = immagine.split()
crema = Image.merge("RGB", (
    r.point(lambda v: 255 if v > 200 else 0),
    g.point(lambda v: 255 if v > 190 else 0),
    b.point(lambda v: 255 if v > 130 else 0),
)).convert("L").point(lambda v: 255 if v == 255 else 0)
sinistra, alto, destra, basso = crema.getbbox()
lato = max(destra - sinistra, basso - alto)
x = (sinistra + destra - lato) // 2
y = (alto + basso - lato) // 2
quadrato = immagine.crop((x, y, x + lato, y + lato))

uscita = radice / "icone"
uscita.mkdir(exist_ok=True)
quadrato.resize((640, 640), Image.LANCZOS).save(
    uscita / "bot-telegram.jpg", quality=92, optimize=True
)

maschera = Image.new("L", (lato * 4, lato * 4), 0)
ImageDraw.Draw(maschera).ellipse((0, 0, lato * 4 - 1, lato * 4 - 1), fill=255)
tonda = quadrato.convert("RGBA")
tonda.putalpha(maschera.resize((lato, lato), Image.LANCZOS))
for n in (64, 128, 256, 512):
    tonda.resize((n, n), Image.LANCZOS).save(uscita / f"avventura-{n}.png", optimize=True)

print(f"ritaglio {lato}x{lato} da ({x}, {y}); icone in {uscita}")
