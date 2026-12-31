#!/usr/bin/env python3
"""Draw mindmirror's app icon at every size macOS asks for, into assets/icon/mindmirror.iconset.

The blue cursor on white, and its reflection below on black. The shape is worked out for each size
from the numbers here, not scaled down from one picture, so every straight line falls on whole
pixels. Needs only Python 3. scripts/bundle-mac.sh turns the folder into the app's .icns.

Usage: scripts/make-icon.py           write the PNGs
       scripts/make-icon.py --check   fail if the PNGs aren't what this script draws
"""

import struct
import sys
import zlib
from pathlib import Path

ICONSET = Path(__file__).resolve().parent.parent / "assets/icon/mindmirror.iconset"

# Apple's macOS icon grid: an 824 px rounded square in the middle of 1024 px.
CANVAS, BODY, CORNER = 1024, 824, 185.4
# The cursor on that grid: an eighth of the square wide, and 5/8 of each half tall.
CURSOR_WIDTH, CURSOR_HEIGHT = 103, 257.5
# The small sizes get a bigger square, or there's no room for the cursor.
SMALL_BODY = {16: 14, 32: 28}

WHITE, BLACK = (255, 255, 255), (0, 0, 0)
CURSOR, REFLECTION = (0x3B, 0x6F, 0xE0), (0x7E, 0xA6, 0xFF)
# A thin line just inside the outline, so white shows on a white window and black on a dark one.
EDGE_ON_WHITE, EDGE_ON_BLACK = (BLACK, 0.16), (WHITE, 0.20)
SHADOW, SHADOW_DROP, SHADOW_BLUR = 0.30, 12, 14

ROWS = 16  # slices per pixel row, for smooth corners


def corner(size, radius):
    """The top left corner of Apple's rounded square: how far in the outline is at each height."""
    r = radius
    curves = [
        ((0, 1.528665), (0, 1.08849296), (0, 0.86840694), (0.07491139, 0.63149379)),
        ((0.07491139, 0.63149379), (0.16905956, 0.37282383), (0.37282383, 0.16905956), (0.63149379, 0.07491139)),
        ((0.63149379, 0.07491139), (0.86840694, 0), (1.08849296, 0), (1.528665, 0)),
    ]
    points = []
    for a, b, c, d in curves:
        for i in range(201):
            t = i / 200
            u = 1 - t
            k = (u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t)
            points.append(tuple(r * sum(w * p[axis] for w, p in zip(k, (a, b, c, d))) for axis in (0, 1)))
    points.reverse()  # from the top down
    insets = []
    at = 0
    for i in range(size * ROWS // 2):
        y = (i + 0.5) / ROWS
        while at + 1 < len(points) and points[at + 1][1] < y:
            at += 1
        if at + 1 == len(points):
            insets.append(0.0)
            continue
        (x0, y0), (x1, y1) = points[at], points[at + 1]
        insets.append(x0 + (x1 - x0) * (y - y0) / (y1 - y0) if y1 > y0 else x1)
    return insets


def rounded_square(canvas, body, radius):
    """How much of each pixel the rounded square covers, 0 to 1."""
    margin = (canvas - body) // 2
    insets = corner(body, radius)
    rows = [[0.0] * canvas for _ in range(canvas)]
    for y in range(body // 2):
        row = [0.0] * canvas
        slices = insets[y * ROWS : (y + 1) * ROWS]
        for x in range(body // 2):
            cover = sum(min(max(x + 1 - inset, 0.0), 1.0) for inset in slices) / ROWS
            row[margin + x] = row[canvas - 1 - margin - x] = cover
            if cover == 1.0:
                inner = body - 2 * x
                row[margin + x : margin + x + inner] = [1.0] * inner
                break
        rows[margin + y] = rows[canvas - 1 - margin - y] = row
    return rows


def blurred(rows, sigma):
    """Three box blurs each way, which is close to a Gaussian one."""
    reach = (sigma * sigma + 0.25) ** 0.5 - 0.5  # each box is 2 * reach + 1 wide
    whole = int(reach)
    part = reach - whole
    width = 2 * reach + 1

    def box(line):
        pad = [0.0] * (whole + 1)
        line = pad + line + pad
        total = sum(line[1 : 2 * whole + 2])
        out = []
        for i in range(len(line) - 2 * whole - 2):
            out.append((total + part * (line[i] + line[i + 2 * whole + 2])) / width)
            total += line[i + 2 * whole + 2] - line[i + 1]
        return out

    for _ in range(2):
        for _ in range(3):
            rows = [box(row) for row in rows]
        rows = [list(column) for column in zip(*rows)]
    return rows


def draw(canvas):
    """One size of the icon, as rows of RGBA bytes."""
    scale = canvas / CANVAS
    body = SMALL_BODY.get(canvas) or 2 * round(BODY * scale / 2)
    margin, middle = (canvas - body) // 2, canvas // 2
    grid = body / BODY
    half_width = max(1, round(CURSOR_WIDTH * grid / 2))
    height = round(CURSOR_HEIGHT * grid)
    edge = max(1, round(canvas / 400))

    shape = rounded_square(canvas, body, CORNER * grid)
    inner = rounded_square(canvas, body - 2 * edge, CORNER * grid - edge)
    # On the small sizes the grid's shadow is thinner than a pixel, so it stops shrinking.
    drop = max(1, round(SHADOW_DROP * scale))
    shadow = blurred(shape, max(0.6, SHADOW_BLUR * scale))
    shadow = [[0.0] * canvas] * drop + shadow[: canvas - drop]

    out = []
    for y in range(canvas):
        top = y < middle
        paper, bar = (WHITE, CURSOR) if top else (BLACK, REFLECTION)
        line, strength = EDGE_ON_WHITE if top else EDGE_ON_BLACK
        in_bar = middle - height <= y < middle + height
        row = bytearray()
        for x in range(canvas):
            cover, under = shape[y][x], shadow[y][x] * SHADOW
            alpha = cover + under * (1 - cover)
            colour = bar if in_bar and middle - half_width <= x < middle + half_width else paper
            if cover > 0:
                outline = strength * (1 - inner[y][x] / cover)
                colour = [c + (e - c) * outline for c, e in zip(colour, line)]
            # The shadow is black, so it adds to alpha and not to the colour.
            row += bytes(int(c * cover / alpha + 0.5) if alpha else 0 for c in colour)
            row.append(int(alpha * 255 + 0.5))
        out.append(bytes(row))
    return out


def png(rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    size = struct.pack(">IIBBBBB", len(rows), len(rows), 8, 6, 0, 0, 0)
    data = zlib.compress(b"".join(b"\0" + row for row in rows), 9)
    return b"\x89PNG\r\n\x1a\n" + b"".join(
        (chunk(b"IHDR", size), chunk(b"sRGB", b"\0"), chunk(b"IDAT", data), chunk(b"IEND", b""))
    )


def pixels(data):
    """What a PNG this script wrote holds, whichever zlib packed it."""
    at, header, packed = 8, b"", b""
    while at < len(data):
        (length,), kind = struct.unpack(">I", data[at : at + 4]), data[at + 4 : at + 8]
        body = data[at + 8 : at + 8 + length]
        header += body if kind == b"IHDR" else b""
        packed += body if kind == b"IDAT" else b""
        at += length + 12
    return header, zlib.decompress(packed)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(__doc__)
    files = {}
    for points in (16, 32, 128, 256, 512):
        files[f"icon_{points}x{points}.png"] = points
        files[f"icon_{points}x{points}@2x.png"] = points * 2
    drawn = {size: png(draw(size)) for size in sorted(set(files.values()))}

    if sys.argv[1:]:
        found = {path.name for path in ICONSET.glob("*")}
        wrong = sorted(found ^ set(files))
        for name in sorted(found & set(files)):
            try:
                same = pixels((ICONSET / name).read_bytes()) == pixels(drawn[files[name]])
            except (struct.error, zlib.error):
                same = False
            if not same:
                wrong.append(name)
        if wrong:
            sys.exit(f"make-icon: {', '.join(wrong)} differ from what this script draws; run it again")
        print("make-icon: ok")
        return
    ICONSET.mkdir(parents=True, exist_ok=True)
    for name, size in files.items():
        (ICONSET / name).write_bytes(drawn[size])
    print(f"make-icon: wrote {len(files)} files to {ICONSET}")


if __name__ == "__main__":
    main()
