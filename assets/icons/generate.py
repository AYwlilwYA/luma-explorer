from pathlib import Path
from PIL import Image, ImageDraw
import io
import math
import struct

out = Path(__file__).parent
sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
names = ['shell-host', 'Luma-Setup', 'luma-settings', 'luma-taskmgr', 'luma-files',
         'luma-terminal', 'luma-ui-studio', 'luma', 'shell-watchdog', 'tray-bridge', 'luma-snip']


def icon(name, size):
    n = size * (12 if size <= 48 else 4)
    im = Image.new('RGBA', (n, n))
    pen = ImageDraw.Draw(im)
    scale = n / 128
    small = size <= 24
    clear = (0, 0, 0, 0)

    def points(coords):
        return [(round(x * scale), round(y * scale)) for x, y in coords]

    def box(l, t, r, b, radius, color):
        pen.rounded_rectangle(points([(l, t), (r, b)]), round(radius * scale), color)

    def disk(x, y, radius, color):
        pen.ellipse(points([(x - radius, y - radius), (x + radius, y + radius)]), color)

    def line(coords, width, color):
        pen.line(points(coords), color, round(width * scale), joint='curve')
        for x, y in coords:
            disk(x, y, width / 2, color)

    def shape(coords, color):
        pen.polygon(points(coords), color)

    if name == 'luma-snip':
        for sx, sy in [(-1,-1), (1,-1), (-1,1), (1,1)]:
            line([(64+sx*x, 64+sy*y) for x, y in [(18,46),(38,46),(46,38),(46,18)]],
                 13 if small else 11, '#429afa')
        disk(64, 64, 24, '#38c5b5')
        disk(64, 64, 11 if small else 13, clear)
    elif name == 'luma-settings':
        teeth = []
        for i in range(8):
            for offset, radius in [(-.5, 45), (-.29, 46), (-.20, 57), (-.14, 59),
                                    (.14, 59), (.20, 57), (.29, 46)]:
                a = (i + offset) * math.pi / 4
                teeth.append((64 + radius * math.cos(a), 64 + radius * math.sin(a)))
        shape(teeth, '#8b9caf')
        disk(64, 64, 30, clear)
        disk(64, 64, 19, '#2587dc')
    elif name == 'luma-files':
        box(7, 19, 53, 72, 8, '#dc8a13')
        shape([(44, 19), (51, 20), (67, 33), (40, 33)], '#dc8a13')
        box(7, 32, 121, 109, 9, '#dc8a13')
        box(16, 41, 112, 84, 4, '#fff1c9')
        box(7, 51, 121, 109, 9, '#ffc443')
    elif name == 'luma-taskmgr':
        for i, (top, tone) in enumerate([(61, '#42b5bf'), (18, '#2397de'), (42, '#3671c2')]):
            x = 12 + i * 36
            box(x, top, x + 28, 111, 5, tone)
    elif name == 'luma-terminal':
        # 与 luma-ui terminal_emblem 同坐标；透明底白色终端框，深色细边兼顾浅色背景。
        frame_d = [(9, 15), (119, 15), (119, 113), (9, 113)]
        chevron = [(27, 40), (54, 64), (27, 88)]
        under = [(62, 88), (88, 88)]
        line(frame_d + [frame_d[0]], 9, '#080e16')
        for a, b in zip(frame_d, frame_d[1:] + [frame_d[0]]):
            line([a, b], 5, '#ffffff')
        for pts, tone in [(chevron, '#ffffff'), (under, '#8acbff')]:
            line(pts, 12, '#080e16')
            line(pts, 8, tone)
    elif name in ('luma', 'shell-host'):
        shape([(12, 87), (46, 15), (79, 15), (43, 101), (32, 108)], '#388ddd')
        shape([(12, 87), (34, 111), (100, 111), (117, 78), (56, 78)], '#39bdc1')
    elif name == 'Luma-Setup':
        shape([(10, 68), (64, 90), (118, 68), (118, 97), (64, 120), (10, 97)], '#327ccb')
        shape([(64, 90), (118, 68), (118, 97), (64, 120)], '#2559a4')
        line([(64, 12), (64, 67)], 14, '#29b7c0')
        line([(41, 45), (64, 69), (87, 45)], 14, '#29b7c0')
    elif name == 'luma-ui-studio':
        box(10, 10, 59, 59, 10, '#7479dd')
        disk(94, 34, 24, '#eb7886')
        box(10, 69, 59, 118, 24, '#e3a03a')
        box(69, 69, 118, 118, 10, '#3aaca9')
    elif name == 'shell-watchdog':
        shape([(64, 6), (115, 25), (111, 72), (99, 94), (85, 107),
               (64, 121), (43, 107), (29, 94), (17, 72), (13, 25)], '#249987')
        line([(37, 62), (57, 81), (92, 44)], 12, '#ffffff')
    elif name == 'tray-bridge':
        for i in range(2):
            y = 16 + i * 53
            box(9, y, 119, y + 42, 8, '#3887c5')
            disk(31, y + 21, 7, clear)
            box(49, y + 17, 99, y + 25, 4, clear)
    else:
        raise ValueError(name)
    return im.resize((size, size), Image.Resampling.BOX)


def build():
    sheet = Image.new('RGB', (900, 216 * ((len(names) + 4) // 5)), '#171921')
    for i, name in enumerate(names):
        start = 6 + len(sizes) * 16
        entries, data = bytearray(), bytearray()
        for n in sizes:
            frame = icon(name, n)
            stream = io.BytesIO()
            frame.save(stream, format='PNG')
            png = stream.getvalue()
            entries.extend(struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(png), start + len(data)))
            data.extend(png)
            if n in (128, 32, 16):
                x, y = {128: (26, 12), 32: (62, 155), 16: (104, 163)}[n]
                sheet.paste(frame, (180 * (i % 5) + x, 216 * (i // 5) + y), frame)
        target = out / (name + '.ico')
        target.write_bytes(struct.pack('<HHH', 0, 1, len(sizes)) + entries + data)
        with Image.open(target) as resource:
            assert resource.ico.sizes() == {(n, n) for n in sizes}
    sheet.save(out / 'overview.png')


if __name__ == '__main__':
    build()
