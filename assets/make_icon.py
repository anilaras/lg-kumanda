#!/usr/bin/env python3
"""LG Kumanda uygulama ikonunu üretir (Pillow gerekir).

Çıktılar (bu dosyanın klasörüne):
  icon.png  – 512x512, pencere ikonu ve Linux .desktop için
  icon.ico  – 16…256 px, Windows .exe ikonu

Kullanım:  python3 assets/make_icon.py
"""
import os
from PIL import Image, ImageDraw

S = 4096          # büyük çizip küçültüyoruz (kenar yumuşatma)
u = S / 1024      # 1024'lük tasarım ızgarasını ölçekle


def box(x0, y0, x1, y1):
    return [x0 * u, y0 * u, x1 * u, y1 * u]


def vgradient(size, top, bottom):
    w, h = size
    g = Image.new("RGBA", size)
    d = ImageDraw.Draw(g)
    for y in range(h):
        t = y / (h - 1)
        c = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3)) + (255,)
        d.line([(0, y), (w, y)], fill=c)
    return g


def rounded_mask(size, rect, radius):
    m = Image.new("L", size, 0)
    ImageDraw.Draw(m).rounded_rectangle(rect, radius=radius, fill=255)
    return m


img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

# Arka plan: yuvarlatılmış kare, mavi geçiş
bg_rect = box(40, 40, 984, 984)
img.paste(vgradient((S, S), (52, 112, 186), (20, 46, 94)), (0, 0), rounded_mask((S, S), bg_rect, 210 * u))
d = ImageDraw.Draw(img)

# TV: açık renk çerçeve + koyu ekran + ayak
d.rounded_rectangle(box(150, 210, 874, 690), radius=56 * u, fill=(236, 240, 247, 255))
d.rounded_rectangle(box(186, 246, 838, 654), radius=30 * u, fill=(16, 22, 36, 255))
d.polygon([(470 * u, 690 * u), (554 * u, 690 * u), (586 * u, 770 * u), (438 * u, 770 * u)], fill=(236, 240, 247, 255))
d.rounded_rectangle(box(360, 760, 664, 794), radius=17 * u, fill=(236, 240, 247, 255))

# Ekranda yayın: kırmızı "oynat" üçgeni ve sinyal halkaları
d.polygon([(408 * u, 352 * u), (408 * u, 548 * u), (578 * u, 450 * u)], fill=(225, 38, 64, 255))
for r, w in ((150, 22), (205, 18)):
    d.arc(box(452 - r, 450 - r, 452 + r, 450 + r), start=-38, end=38, fill=(120, 170, 235, 255), width=int(w * u))

# Kumanda: sağ altta, TV'nin önünde
rx0, ry0, rx1, ry1 = 676, 470, 850, 940
d.rounded_rectangle(box(rx0 - 14, ry0 - 14, rx1 + 14, ry1 + 14), radius=92 * u, fill=(20, 46, 94, 255))  # kontur
d.rounded_rectangle(box(rx0, ry0, rx1, ry1), radius=80 * u, fill=(48, 54, 68, 255))
cx = (rx0 + rx1) / 2
d.ellipse(box(cx - 26, 520, cx + 26, 572), fill=(225, 38, 64, 255))                      # güç tuşu
d.ellipse(box(cx - 62, 612, cx + 62, 736), outline=(200, 208, 222, 255), width=int(16 * u))  # yön halkası
d.ellipse(box(cx - 24, 650, cx + 24, 698), fill=(200, 208, 222, 255))                    # OK
for row in range(2):                                                                       # sayı tuşları
    for col in range(3):
        x = cx - 50 + col * 50
        y = 790 + row * 56
        d.ellipse(box(x - 15, y - 15, x + 15, y + 15), fill=(150, 160, 178, 255))

here = os.path.dirname(os.path.abspath(__file__))
big = img.resize((1024, 1024), Image.LANCZOS)
big.resize((512, 512), Image.LANCZOS).save(os.path.join(here, "icon.png"), optimize=True)
big.save(os.path.join(here, "icon.ico"), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print("icon.png ve icon.ico üretildi")
