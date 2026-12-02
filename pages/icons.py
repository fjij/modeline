"""Draws the apps' icons as PNGs, with no libraries. Usage: python3 icons.py <repo root>"""
import struct
import sys
import zlib


def rgb(code):
    return tuple(int(code[i:i + 2], 16) for i in (1, 3, 5))


def cover(x, y, box, radius):
    """How much of the pixel at (x, y) a rounded box covers, 0 to 1. All in pixels."""
    x0, y0, x1, y1 = box
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    dx, dy = abs(x - cx) - ((x1 - x0) / 2 - radius), abs(y - cy) - ((y1 - y0) / 2 - radius)
    outside = (max(dx, 0) ** 2 + max(dy, 0) ** 2) ** 0.5 + min(max(dx, dy), 0) - radius
    return min(1.0, max(0.0, 0.5 - outside))


def png(path, size, background, corner, shapes):
    """`shapes` are (colour, box, radius) in fractions of the icon's side. `corner` rounds the background."""
    rows = []
    for py in range(size):
        row = bytearray([0])
        for px in range(size):
            x, y = px + 0.5, py + 0.5
            r, g, b = rgb(background)
            alpha = cover(x, y, (0, 0, size, size), corner * size)
            for colour, box, radius in shapes:
                a = cover(x, y, tuple(v * size for v in box), radius * size)
                r, g, b = (round(old * (1 - a) + new * a) for old, new in zip((r, g, b), rgb(colour)))
            row += bytes((r, g, b, round(alpha * 255)))
        rows.append(bytes(row))

    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))

    header = struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)
    with open(path, 'wb') as out:
        out.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(b''.join(rows), 9)) + chunk(b'IEND', b''))


ICONS = {
    # Three columns of a board.
    'kanban': ('#1f2430', [('#60a5fa', (0.23, 0.26, 0.38, 0.74), 0.03), ('#fbbf24', (0.425, 0.26, 0.575, 0.58), 0.03), ('#34d399', (0.62, 0.26, 0.77, 0.67), 0.03)]),
    # A diff: a line added, a line removed, a line kept.
    'review': ('#1f2430', [('#22c55e', (0.25, 0.29, 0.75, 0.39), 0.03), ('#ef4444', (0.25, 0.45, 0.60, 0.55), 0.03), ('#9ca3af', (0.25, 0.61, 0.68, 0.71), 0.03)]),
}

root = sys.argv[1]
for app, (background, shapes) in ICONS.items():
    png(f'{root}/apps/{app}/icon-192.png', 192, background, 0.2, shapes)
    png(f'{root}/apps/{app}/icon-512.png', 512, background, 0.2, shapes)
    # Full bleed: the platform cuts its own shape out of it.
    png(f'{root}/apps/{app}/icon-maskable-512.png', 512, background, 0, shapes)
