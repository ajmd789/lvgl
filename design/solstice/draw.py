"""Regenerate the RGB565 dial pack and the matching file:// browser atlas (Pillow)."""
import base64
import io
import json
import math
import struct
from functools import lru_cache
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).resolve().parent
S = 4
INK = '#111e26'
MINT = '#83e6ce'
MILK = '#f6e8cc'
AMBER = '#ffae72'
SLATE = '#8ea9ad'
MONO = '/System/Library/Fonts/Menlo.ttc'
DIN = '/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf'
CN = '/System/Library/Fonts/STHeiti Medium.ttc'


class Art:
    def __init__(self, w, h):
        self.im = Image.new('RGB', (w*S, h*S), INK)
        self.d = ImageDraw.Draw(self.im)

    def line(self, pts, color, width=1):
        self.d.line([(round(x*S), round(y*S)) for x, y in pts], fill=color,
                    width=round(width*S), joint='curve')

    def polygon(self, pts, color):
        self.d.polygon([(round(x*S), round(y*S)) for x, y in pts], fill=color)

    def rect(self, box, color):
        self.d.rectangle(tuple(round(v*S) for v in box), fill=color)

    def text(self, xy, txt, size, color, font=MONO, anchor='mm'):
        self.d.text(tuple(round(v*S) for v in xy), txt, font=face(font, size),
                    fill=color, anchor=anchor)

    def finish(self):
        return self.im.resize((self.im.width//S, self.im.height//S), Image.Resampling.LANCZOS)


@lru_cache(None)
def face(path, size):
    return ImageFont.truetype(path, round(size*S))


def plate():
    a = Art(240, 240)
    # Graduations stop on either side of the main reading.
    for deg in range(0, 360, 4):
        t = math.radians(deg-90)
        major = deg % 20 == 0
        length = 5 if major else 2.2
        color = '#b88764' if deg in (0, 80, 280) else ('#4d666c' if major else '#334952')
        a.line([(119.5+r*math.cos(t), 119.5+r*math.sin(t))
                for r in (115-length, 115)], color, 1.2 if major else .8)
    # Engraved sunrise panorama, composed in three planes.
    for x,y in [(72,37),(86,28),(153,31),(167,45),(94,18),(61,50),(149,18)]:
        a.rect((x,y,x+1,y+1), '#91aaa9')
    for y in range(22,57):
        if y in (44,48,49,53,54):
            continue
        dx = math.sqrt(max(0, 18**2-(y-40)**2))
        k = (y-22)/35
        c = (255, int(205-99*k), int(134-49*k))
        a.rect((120-dx,y,120+dx,y+.9), c)
    far = [(48,62),(60,55),(69,56),(85,44),(92,47),(100,41),(112,49),
           (122,45),(136,55),(149,41),(154,43),(160,38),(174,50),(184,49),(192,57)]
    a.polygon(far+[(192,63),(48,63)], '#294a56')
    a.line(far, '#6eaaa9', .85)
    near = [(43,64),(65,60),(80,62),(93,54),(103,56),(120,46),(130,52),
            (139,50),(155,59),(164,56),(177,60),(194,58)]
    a.polygon(near+[(194,65),(43,65)], '#1b333d')
    a.line(near, '#dd956d', .9)
    a.line([(67,65),(173,65)], '#344e55')
    a.text((120,74),'A I R   T E M P',8.5,'#afc3bf')
    a.line([(62,74),(79,74)],'#4a625f')
    a.line([(161,74),(178,74)],'#4a625f')
    a.rect((124,134,130,140), AMBER)
    a.text((191,97),'°C',21,MILK,DIN)
    # The two eyes and smile echo the original LCD.
    for x in (184,195):
        a.line([(x,122),(x+2,119.5),(x+4,122)], MINT,1.4)
    a.line([(188,126),(190,128),(194,128),(196,126)], MINT,1.2)
    a.line([(34,150),(206,150)],'#425861')
    a.line([(34,150),(52,150)],AMBER,1.4)
    a.line([(188,150),(206,150)],MINT,1.4)
    a.line([(120,159),(120,189)],'#34474f')
    a.text((79,160),'T I M E',9,SLATE)
    a.text((162,160),'R H',9,MINT)
    a.text((188,180),'%',14,MINT,DIN)
    a.line([(68,197),(172,197)],'#34474f')
    a.text((104,207),'.',12,SLATE)
    a.line([(131,203),(131,212)],'#496068')
    return a.finish()


def segment(digit):
    a = Art(44,61)
    # Slight forward rake, cut ends and narrow insulating gaps.
    shapes = [
        [(6,1),(33,1),(28,6),(10,6)],
        [(34,2),(34,25),(30,29),(28,26),(28,9)],
        [(33,32),(33,54),(28,50),(28,36),(31,31)],
        [(5,59),(32,59),(27,54),(10,54)],
        [(3,33),(7,31),(9,35),(9,50),(3,56)],
        [(3,3),(9,9),(9,25),(6,28),(3,25)],
        [(7,30),(11,27),(27,27),(30,30),(26,33),(11,33)],
    ]
    masks = ['abcdef','bc','abdeg','abcdg','bcfg','acdfg','acdefg','abc',
             'abcdefg','abcdfg','g','']
    for i, pts in enumerate(shapes):
        active = 'abcdefg'[i] in masks[digit]
        col = ['#ffdaa1','#ffca90','#ffb87e','#ffa875','#ffb67e','#ffd69c','#ffc38b'][i]
        a.polygon([(x+(60-y)*.102,y) for x,y in pts], col if active else '#1d2b32')
    return a.finish()


def text_tiles(w, h, strings, size, color, font):
    tiles = []
    for value in strings:
        a = Art(w,h)
        a.text((w/2,h/2), value, size, color, font)
        tiles.append(a.finish())
    return tiles


# The scene is an ordered set of destination rectangles and sprite banks.
banks = {
    'plate': [plate()],
    'temp': [segment(i) for i in range(12)],
    'time': text_tiles(13,26,'0123456789:',23,MILK,DIN),
    'rh': text_tiles(13,26,'0123456789- ',23,MINT,DIN),
    'date': text_tiles(8,15,'0123456789',12,'#c1d0ca',MONO),
    'weekday': text_tiles(29,17,['周'+d for d in '一二三四五六日'],12,'#c1d0ca',CN),
}
slots = [('plate',0,0), ('temp',32,81), ('temp',77,81), ('temp',132,81)]
slots += [('time',x,166) for x in (47,60,72,83,96)]
slots += [('rh',x,166) for x in (140,153,166)]
slots += [('date',x,200) for x in (84,92,108,116)]
slots += [('weekday',138,199)]


def export():
    # Each LVGL image is contiguous in flash. The browser uses a vertical strip
    # of the same quantized images and destination rectangles.
    data = bytearray()
    strip = Image.new('RGB',(240,sum(img.height for bank in banks.values() for img in bank)))
    y = 0
    native, browser = {}, {}
    for name, bank in banks.items():
        w,h = bank[0].size
        native[name] = (w,h,len(bank),len(data))
        browser[name] = (w,h,y)
        for img in bank:
            result = bytearray()
            for r,g,b in img.getdata():
                r,g,b = r>>3,g>>2,b>>3
                data.extend(struct.pack('<H', r<<11 | g<<5 | b))
                result.extend(((r<<3)|(r>>2), (g<<2)|(g>>4), (b<<3)|(b>>2)))
            strip.paste(Image.frombytes('RGB',(w,h),bytes(result)),(0,y))
            y += h
    header = bytearray()
    for name,x,y in slots:
        w,h,count,offset = native[name]
        header.extend(struct.pack('<BBBBII',x,y,w,h,count,12*len(slots)+offset))
    (OUT/'dial.rgb565').write_bytes(header+data)
    png = io.BytesIO()
    strip.save(png,format='PNG',optimize=True)
    url = 'data:image/png;base64,'+base64.b64encode(png.getvalue()).decode()
    rects = [[x,y,*browser[name]] for name,x,y in slots]
    (OUT/'atlas.js').write_text('// Generated by draw.py\nconst dialRects = '+json.dumps(rects)+
                                ';\nconst dialPng = '+json.dumps(url)+';\n')


if __name__ == '__main__':
    export()
