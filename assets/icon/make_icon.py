"""Draws the Model Viewer app icon.

An isometric cube with an orbit ring and a "camera" dot on a deep blue to
teal rounded square. Writes icon.png (1024 px), icon-256.png (window icon),
ModelViewer.ico (Windows, 16-256 px) and ModelViewer.icns (macOS, 16-1024 px,
on Apple's icon grid: an 824 px body with a soft shadow) next to this script.

    python assets/icon/make_icon.py

Needs Pillow. The generated files are committed; run this only to change
the design.
"""

import math
import os

from PIL import Image, ImageChops, ImageDraw, ImageFilter

S = 1024            # master size
SS = 4              # supersampling for smooth edges
N = S * SS
HERE = os.path.dirname(os.path.abspath(__file__))


def lerp(a, b, t):
    return tuple(int(round(x + (y - x) * t)) for x, y in zip(a, b))


def background():
    """Rounded square with a diagonal gradient and a soft top highlight."""
    top_left, bottom_right = (24, 28, 78), (8, 128, 140)
    grad = Image.new("RGB", (N, N))
    px = grad.load()
    step = 8
    for y in range(0, N, step):
        for x in range(0, N, step):
            t = (x + y) / (2 * N)
            c = lerp(top_left, bottom_right, t)
            for dy in range(step):
                for dx in range(step):
                    px[x + dx, y + dy] = c
    grad = grad.filter(ImageFilter.GaussianBlur(step))

    glow = Image.new("L", (N, N), 0)
    ImageDraw.Draw(glow).ellipse((-N * 0.2, -N * 0.55, N * 1.2, N * 0.45), fill=34)
    glow = glow.filter(ImageFilter.GaussianBlur(N // 12))
    grad = Image.composite(Image.new("RGB", (N, N), (255, 255, 255)), grad, glow)

    mask = Image.new("L", (N, N), 0)
    m = int(N * 0.04)
    ImageDraw.Draw(mask).rounded_rectangle((m, m, N - m, N - m), radius=int(N * 0.22), fill=255)
    img = grad.convert("RGBA")
    img.putalpha(mask)
    return img


def iso(cx, cy, size, p):
    """Isometric projection of a cube-space point (x right, y depth, z up)."""
    x, y, z = p
    a = math.radians(30)
    sx = cx + (x - y) * math.cos(a) * size
    sy = cy + (x + y) * math.sin(a) * size - z * size
    return (sx, sy)


def cube(img):
    d = ImageDraw.Draw(img)
    cx, cy, size = N * 0.5, N * 0.555, N * 0.235
    P = lambda *p: iso(cx, cy, size, p)
    h = 0.5
    top = [P(-h, -h, h), P(h, -h, h), P(h, h, h), P(-h, h, h)]
    left = [P(-h, h, h), P(h, h, h), P(h, h, -h), P(-h, h, -h)]
    right = [P(h, -h, h), P(h, h, h), P(h, h, -h), P(h, -h, -h)]

    # Soft shadow under the cube.
    shadow = Image.new("L", (N, N), 0)
    sd = ImageDraw.Draw(shadow)
    w = size * 1.5
    sd.ellipse((cx - w, cy + size * 0.95, cx + w, cy + size * 1.35), fill=110)
    shadow = shadow.filter(ImageFilter.GaussianBlur(N // 60))
    img.paste((0, 20, 40, 255), (0, 0), shadow)

    d.polygon(top, fill=(150, 240, 255))
    d.polygon(left, fill=(60, 170, 220))
    d.polygon(right, fill=(28, 104, 168))

    # Glowing edges.
    edges = Image.new("L", (N, N), 0)
    ed = ImageDraw.Draw(edges)
    lw = int(N * 0.010)
    for face in (top, left, right):
        ed.line(face + [face[0]], fill=255, width=lw, joint="curve")
    glow = edges.filter(ImageFilter.GaussianBlur(N // 150))
    img.paste((200, 250, 255, 255), (0, 0), ImageChops.lighter(glow, edges))


def orbit(img, front):
    """The orbit ring (back or front half) and the camera dot."""
    cx, cy = N * 0.5, N * 0.53
    rx, ry = N * 0.41, N * 0.14
    tilt = math.radians(-14)
    layer = Image.new("L", (N, N), 0)
    d = ImageDraw.Draw(layer)
    pts = []
    for i in range(361):
        a = math.radians(i)
        if (math.sin(a) > 0) != front:
            pts.append(None)
            continue
        x, y = rx * math.cos(a), ry * math.sin(a)
        pts.append((cx + x * math.cos(tilt) - y * math.sin(tilt),
                    cy + x * math.sin(tilt) + y * math.cos(tilt)))
    seg = []
    for p in pts + [None]:
        if p is None:
            if len(seg) > 1:
                d.line(seg, fill=235 if front else 110, width=int(N * 0.018), joint="curve")
            seg = []
        else:
            seg.append(p)
    glow = layer.filter(ImageFilter.GaussianBlur(N // 120))
    img.paste((255, 214, 120, 255), (0, 0), ImageChops.lighter(glow, layer))

    if front:
        a = math.radians(35)
        x, y = rx * math.cos(a), ry * math.sin(a)
        px = cx + x * math.cos(tilt) - y * math.sin(tilt)
        py = cy + x * math.sin(tilt) + y * math.cos(tilt)
        dot = Image.new("L", (N, N), 0)
        r = N * 0.042
        ImageDraw.Draw(dot).ellipse((px - r, py - r, px + r, py + r), fill=255)
        halo = dot.filter(ImageFilter.GaussianBlur(N // 40))
        img.paste((255, 196, 90, 255), (0, 0), halo)
        img.paste((255, 245, 220, 255), (0, 0), dot)


def main():
    img = background()
    mask = img.getchannel("A")
    orbit(img, front=False)
    cube(img)
    orbit(img, front=True)
    img.putalpha(ImageChops.multiply(img.getchannel("A"), mask))
    master = img.resize((S, S), Image.LANCZOS)
    master.save(os.path.join(HERE, "icon.png"))
    master.resize((256, 256), Image.LANCZOS).save(os.path.join(HERE, "icon-256.png"))
    sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    master.save(os.path.join(HERE, "ModelViewer.ico"), sizes=sizes)
    macos_icon(master).save(os.path.join(HERE, "ModelViewer.icns"))
    print("wrote icon.png, icon-256.png, ModelViewer.ico, ModelViewer.icns")


def macos_icon(master):
    """The icon on macOS's grid: the rounded square at 824 of 1024 px,
    centred, with a soft drop shadow, like the system's app icons."""
    body = 824
    # The master's square fills 92% of it; scale so the square is `body`.
    scaled = int(round(body / 0.92))
    art = master.resize((scaled, scaled), Image.LANCZOS)
    canvas = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    off = (S - scaled) // 2
    shadow_alpha = art.getchannel("A").point(lambda a: a * 0.45)
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    shadow.paste((0, 0, 0, 255), (off, off + 12), shadow_alpha)
    shadow = shadow.filter(ImageFilter.GaussianBlur(14))
    canvas.alpha_composite(shadow)
    canvas.alpha_composite(art, (off, off))
    return canvas


if __name__ == "__main__":
    main()
