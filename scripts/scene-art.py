"""Draws the silhouettes of the app's scenes into src/themes/art (needs Pillow and numpy).

Every figure is built from tapered limbs or curves, so the art is our own, can be
drawn again at any size, and stays a few kilobytes. Run: python3 scripts/scene-art.py
"""
import math
import random
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter

OUT = Path(__file__).resolve().parent.parent / "src" / "themes" / "art"
SS = 4  # drawn four times larger, then reduced


class Shape:
    """A mask in its own units, drawn oversized and softened into one organic outline."""

    def __init__(self, w, h):
        self.w, self.h = w, h
        self.mask = Image.new("L", (w * SS, h * SS), 0)
        self.d = ImageDraw.Draw(self.mask)

    def dot(self, x, y, r, v=255):
        self.d.ellipse([(x - r) * SS, (y - r) * SS, (x + r) * SS, (y + r) * SS], fill=v)

    def limb(self, pts, radii, v=255):
        for (x0, y0), (x1, y1), r0, r1 in zip(pts, pts[1:], radii, radii[1:]):
            n = max(2, int(math.hypot(x1 - x0, y1 - y0) * 2))
            for i in range(n + 1):
                k = i / n
                self.dot(x0 + (x1 - x0) * k, y0 + (y1 - y0) * k, r0 + (r1 - r0) * k, v)

    def curve(self, p0, p1, p2, r0, r1, v=255, n=40):
        pts = []
        for i in range(n + 1):
            k = i / n
            pts.append(((1 - k) ** 2 * p0[0] + 2 * k * (1 - k) * p1[0] + k * k * p2[0],
                        (1 - k) ** 2 * p0[1] + 2 * k * (1 - k) * p1[1] + k * k * p2[1]))
        self.limb(pts, [r0 + (r1 - r0) * i / n for i in range(n + 1)], v)
        return pts

    def poly(self, pts, v=255):
        self.d.polygon([(x * SS, y * SS) for x, y in pts], fill=v)

    def soft(self, r):
        m = self.mask.filter(ImageFilter.GaussianBlur(r * SS))
        self.mask = m.point(lambda p: max(0, min(255, (p - 118) * 14)))
        self.d = ImageDraw.Draw(self.mask)

    def image(self, scale=1.0):
        return self.mask.resize((round(self.w * scale), round(self.h * scale)), Image.LANCZOS)


def save(name, alpha, color, quality=80):
    im = Image.new("RGBA", alpha.size, color + (0,))
    im.putalpha(alpha)
    save_rgba(name, im, quality)


def save_rgba(name, im, quality=80):
    im.save(OUT / f"{name}.webp", quality=quality, alpha_quality=90, method=6)
    print(name, im.size, (OUT / f"{name}.webp").stat().st_size)


# ---------- Reindeer: eight frames of a gallop ------------------------------------
def reindeer(p, antlers=True):
    s = Shape(220, 190)
    bob = 5 * math.sin(2 * math.pi * p + 0.6)
    pitch = math.radians(5 * math.sin(2 * math.pi * p + 1.9))
    cx, cy = 100, 108 + bob

    def at(x, y):
        return cx + x * math.cos(pitch) - y * math.sin(pitch), cy + x * math.sin(pitch) + y * math.cos(pitch)

    def leg(x, y, phase, hind):
        a = 2 * math.pi * (p + phase)
        up = math.radians((-4 if hind else 6) + 40 * math.sin(a))
        bend = math.radians(8 + 78 * max(0.0, math.cos(a + 0.25)) ** 1.2)
        hx, hy = at(x, y)
        kx, ky = hx + 27 * math.sin(up), hy + 27 * math.cos(up)
        low = up - bend
        ax, ay = kx + 24 * math.sin(low), ky + 24 * math.cos(low)
        fx, fy = ax + 7 * math.sin(low + 0.45), ay + 7 * math.cos(low + 0.45)
        s.limb([(hx, hy), (kx, ky), (ax, ay), (fx, fy)], [11 if hind else 8.5, 4.4, 2.6, 3.2])

    for args in ((26, 6, 0.10, False), (30, 6, 0.0, False), (-36, 4, 0.56, True), (-32, 4, 0.46, True)):
        leg(*args)
    s.limb([at(-36, -2), at(-10, 1), at(16, 1), at(32, -3)], [15, 13.5, 15, 14])
    s.limb([at(32, -8), at(46, -24), at(56, -38)], [12.5, 9, 7])
    s.limb([at(36, 2), at(48, -14)], [8, 6])  # the ruff under the neck
    s.limb([at(56, -40), at(66, -37), at(78, -31)], [7.4, 6, 4])
    s.limb([at(52, -44), at(43, -49)], [3, 1.4])
    s.limb([at(-49, -8), at(-56, -13)], [4.5, 2.4])
    s.soft(1.5)
    if antlers:
        for dx, dy in ((0, 0), (6, 2)):
            b = [at(54 + dx, -45 + dy), at(44 + dx, -60 + dy), at(42 + dx, -76 + dy), at(54 + dx, -92 + dy)]
            s.limb(b, [2.1, 1.9, 1.6, 0.9])
            s.limb([b[2], at(33 + dx, -86 + dy)], [1.5, 0.8])
            s.limb([at(43 + dx, -68 + dy), at(33 + dx, -72 + dy)], [1.4, 0.8])
            s.limb([at(48 + dx, -85 + dy), at(45 + dx, -95 + dy)], [1.4, 0.8])
            s.limb([b[0], at(64 + dx, -56 + dy), at(69 + dx, -64 + dy)], [1.7, 1.4, 0.8])
    return s.image()


def strip(frames):
    w, h = frames[0].size
    out = Image.new("L", (w * len(frames), h), 0)
    for i, f in enumerate(frames):
        out.paste(f, (i * w, 0))
    return out


def sleigh():
    s = Shape(300, 190)
    # Body: a high curled back, a low side and a rolled front.
    s.poly([(38, 70), (52, 66), (64, 92), (92, 104), (168, 104), (196, 92), (208, 70), (222, 72), (220, 104), (200, 134), (172, 146), (92, 146), (62, 134), (46, 108)])
    s.curve((208, 74), (216, 52), (232, 60), 4, 3)
    s.curve((44, 74), (26, 60), (40, 50), 4, 3)
    s.soft(1.4)
    s.limb([(58, 164), (208, 164)], [2.6, 2.6])
    s.curve((208, 164), (246, 162), (238, 130), 2.6, 2)
    for x in (92, 170):
        s.limb([(x, 144), (x - 4, 164)], [2.4, 2.2])
    # The sack behind, the driver in front.
    bag = Shape(300, 190)
    bag.dot(86, 74, 30); bag.dot(76, 56, 20); bag.dot(104, 60, 18); bag.limb([(76, 42), (70, 28)], [8, 10])
    bag.limb([(146, 104), (148, 74)], [25, 19]); bag.dot(152, 46, 13)
    bag.limb([(150, 74), (176, 86), (196, 78)], [9, 7, 6])
    bag.limb([(150, 36), (142, 22), (124, 24)], [11, 7, 3]); bag.dot(120, 26, 5)
    bag.limb([(158, 56), (160, 68)], [9, 7])
    bag.soft(1.6)
    s.mask = ImageChops.lighter(s.mask, bag.mask); s.d = ImageDraw.Draw(s.mask)
    s.limb([(196, 78), (298, 92)], [0.9, 0.9])
    return s.image()


# ---------- Trees and land --------------------------------------------------------
def palm(seed, lean):
    rng = random.Random(seed)
    s = Shape(420, 560)
    top = (210 + lean, 170)
    trunk = s.curve((200, 560), (190 + lean * 0.1, 360), top, 11, 5.5, n=90)
    for i, (x, y) in enumerate(trunk):
        if i % 4 == 0:
            s.dot(x, y, 11 - 5.2 * i / 90 + 1.1)
    for a, L in ((176, 150), (202, 168), (228, 160), (256, 138), (286, 140), (314, 162), (340, 170), (6, 150), (150, 112), (32, 112)):
        r = math.radians(a + rng.uniform(-5, 5))
        # Fronds leave the crown straight, then bow under their own weight.
        tip = (top[0] + L * math.cos(r), top[1] + L * 0.62 * math.sin(r) + 48)
        mid = (top[0] + L * 0.6 * math.cos(r), top[1] + L * 0.95 * math.sin(r) - 22)
        spine = s.curve(top, mid, tip, 2.6, 0.7, n=44)
        for i in range(4, 44):
            (x0, y0), (x1, y1) = spine[i - 1], spine[min(44, i + 1)]
            t = math.atan2(y1 - y0, x1 - x0)
            size = 27 * math.sin(math.pi * min(1, 0.2 + i / 52)) ** 0.7
            for side in (-1, 1):
                g = t + side * (0.8 - 0.4 * i / 44)
                ex, ey = x1 + size * math.cos(g), y1 + size * math.sin(g) + size * 0.3
                s.poly([(x0, y0), ((x0 + x1) / 2, (y0 + y1) / 2 + 1.2), (ex + rng.uniform(-1.5, 1.5), ey)])
    for dx, dy in ((-9, 8), (3, 12), (11, 6)):
        s.dot(top[0] + dx, top[1] + dy, 7)
    return s.image()


def ridge(w, h, seed, rough, base, amp):
    """A line of hills that repeats: built from waves that fit the width."""
    rng = random.Random(seed)
    waves = [(k, rng.uniform(0, 6.28), 1 / k**rough) for k in range(1, 26)]
    total = sum(a for *_, a in waves)
    return [(x, base - amp * sum(a * math.sin(2 * math.pi * k * x / w + f) for k, f, a in waves) / total * 2.2) for x in range(0, w + 1, 2)]


def island(seed):
    s = Shape(900, 90)
    line = ridge(900, 90, seed, 1.1, 58, 30)
    env = lambda x: max(0, math.sin(math.pi * min(1, max(0, (x - 60) / 780)))) ** 0.7
    s.poly([(60, 90)] + [(x, 90 - (90 - y) * env(x)) for x, y in line if 60 <= x <= 840] + [(840, 90)])
    return s.image()


def pines(w, h, seed, count, lo, hi):
    rng = random.Random(seed)
    s = Shape(w, h)
    line = ridge(w, h, seed, 1.5, h - 34, 14)
    s.poly([(0, h)] + line + [(w, h)])
    for _ in range(count):
        x = rng.uniform(0, w)
        H = rng.uniform(lo, hi)
        y = line[min(len(line) - 1, int(x / 2))][1] + 5
        for ox in (-w, 0, w):
            X = x + ox
            if X < -60 or X > w + 60:
                continue
            tiers = 9
            for i in range(tiers):
                k = i / tiers
                half = H * 0.24 * (1 - k) ** 0.9 + 1.2
                ty = y - H * k
                pts = [(X, ty - H * 0.2)]
                for j in range(7):
                    f = j / 6
                    pts.append((X + half * (2 * f - 1) * -1, ty + (3 if j % 2 else 0) - 3 * abs(2 * f - 1) * -1))
                s.poly(pts)
    return s.image()


def bare_tree():
    rng = random.Random(12)
    s = Shape(460, 520)

    def branch(x, y, a, L, r, depth):
        bend = rng.uniform(-0.35, 0.35)
        ex, ey = x + L * math.cos(a), y + L * math.sin(a)
        mx, my = x + L * 0.5 * math.cos(a + bend), y + L * 0.5 * math.sin(a + bend)
        s.curve((x, y), (mx, my), (ex, ey), r, r * 0.66, n=18)
        if depth:
            for _ in range(rng.choice((2, 2, 3))):
                branch(ex, ey, a + rng.uniform(-0.85, 0.85), L * rng.uniform(0.62, 0.82), r * 0.62, depth - 1)

    s.limb([(236, 520), (230, 400)], [28, 17])
    for a, L in ((-2.35, 110), (-1.75, 130), (-1.1, 118), (-0.5, 96)):
        branch(230, 404, a, L, 12, 5)
    for x in (196, 270, 292):
        s.curve((236, 500), (x, 500), (x + (x - 236) * 0.9, 520), 12, 3)
    return s.image()


# ---------- Buildings ---------------------------------------------------------------
def spire(s, x, base, H, W):
    """A chedi: stepped foot, bell, rings and a needle."""
    y = base
    for k, f in ((0.10, 1.0), (0.07, 0.86), (0.06, 0.72)):
        s.poly([(x - W * f, y), (x + W * f, y), (x + W * f, y - H * k), (x - W * f, y - H * k)]); y -= H * k
    bell = [(0.62, 0), (0.56, 0.05), (0.42, 0.13), (0.33, 0.2), (0.27, 0.25)]
    s.poly([(x - W * w, y - H * h) for w, h in bell] + [(x + W * w, y - H * h) for w, h in reversed(bell)]); y -= H * 0.25
    for i in range(9):
        w = W * 0.25 * (1 - i / 10)
        s.poly([(x - w, y), (x + w, y), (x + w * 0.86, y - H * 0.02), (x - w * 0.86, y - H * 0.02)]); y -= H * 0.022
    s.poly([(x - W * 0.045, y), (x + W * 0.045, y), (x, y - H * 0.3)])


def temple_roof(s, x, base, W, H):
    s.poly([(x - W * 0.42, base), (x + W * 0.42, base), (x + W * 0.42, base - H * 0.36), (x - W * 0.42, base - H * 0.36)])
    for k, w in ((0.30, 0.56), (0.46, 0.44), (0.6, 0.32)):
        y = base - H * k
        s.poly([(x - W * w, y), (x + W * w, y), (x + W * w * 0.5, y - H * 0.2), (x, y - H * 0.42), (x - W * w * 0.5, y - H * 0.2)])
        for d in (-1, 1):
            s.curve((x + d * W * w, y), (x + d * W * (w + 0.03), y - H * 0.03), (x + d * W * (w + 0.05), y - H * 0.1), 1.6, 0.5, n=10)
    s.curve((x, base - H * 0.98), (x + 2, base - H * 1.06), (x - 3, base - H * 1.14), 1.6, 0.5, n=10)


def temples():
    s = Shape(1200, 190)
    s.poly([(0, 190)] + ridge(1200, 190, 5, 1.4, 172, 6) + [(1200, 190)])
    for x, H, W in ((170, 165, 40), (112, 84, 20), (228, 84, 20), (690, 140, 32), (980, 108, 26)):
        spire(s, x, 178, H, W)
    for x, W, H in ((360, 130, 84), (820, 150, 96), (1100, 100, 66)):
        temple_roof(s, x, 178, W, H)
    rng = random.Random(4)
    for _ in range(120):
        x = rng.choice((rng.uniform(420, 640), rng.uniform(1000, 1190), rng.uniform(0, 90), rng.uniform(260, 300)))
        s.dot(x, 176 - rng.uniform(0, 10), rng.uniform(6, 13))
    return s.image()


def skyline():
    rng = random.Random(21)
    s, lit = Shape(1200, 210), Shape(1200, 210)
    x = 0
    while x < 1200:
        w = rng.uniform(22, 58)
        tall = 60 + 110 * abs(math.sin(x / 210)) * rng.uniform(0.5, 1)
        w = min(w, 1200 - x)
        s.poly([(x, 210), (x, 210 - tall), (x + w, 210 - tall), (x + w, 210)])
        kind = rng.random()
        if kind < 0.25:
            s.limb([(x + w / 2, 210 - tall), (x + w / 2, 184 - tall)], [1.4, 0.5])
        elif kind < 0.45:
            s.poly([(x, 211 - tall), (x + w, 211 - tall), (x + w * 0.7, 198 - tall), (x + w * 0.3, 198 - tall)])
        for wy in range(int(216 - tall), 200, 7):
            for wx in range(int(x + 5), int(x + w - 5), 6):
                if rng.random() < 0.3:
                    lit.poly([(wx, wy), (wx + 2.4, wy), (wx + 2.4, wy + 3.2), (wx, wy + 3.2)], rng.randint(90, 255))
        x += w
    im = Image.new("RGBA", (1200, 210), (14, 13, 34, 0)); im.putalpha(s.image())
    glow = Image.new("RGBA", (1200, 210), (255, 206, 120, 0)); glow.putalpha(lit.image())
    return Image.alpha_composite(im, glow)


# ---------- Small figures -------------------------------------------------------------
def boat():
    s = Shape(200, 210)
    s.poly([(24, 166), (182, 160), (160, 188), (48, 188)])
    s.limb([(100, 166), (100, 14)], [1.8, 1.2])
    s.poly([(105, 22), (105, 152), (168, 150), (140, 92)])
    s.poly([(95, 30), (95, 152), (42, 154), (66, 104)])
    s.poly([(100, 14), (118, 19), (100, 25)])
    return s.image()


def bat(flap):
    s = Shape(160, 110)
    cx, cy = 80, 58
    s.limb([(cx, cy - 8), (cx, cy + 14)], [8, 5])
    s.dot(cx, cy - 14, 7)
    for d in (-1, 1):
        s.poly([(cx + d * 2, cy - 18), (cx + d * 6, cy - 28), (cx + d * 8, cy - 15)])
        w = 66
        up = -34 * flap
        tip = (cx + d * w, cy + up)
        el = (cx + d * w * 0.5, cy - 16 + up * 0.55)
        s.poly([(cx + d * 3, cy - 8), el, tip, (cx + d * w * 0.80, cy + 12 + up * 0.55), (cx + d * w * 0.66, cy + 4 + up * 0.4),
                (cx + d * w * 0.50, cy + 20 + up * 0.25), (cx + d * w * 0.34, cy + 8), (cx + d * w * 0.16, cy + 20), (cx + d * 2, cy + 10)])
    s.soft(0.5)
    return s.image()


def gradient(alpha, stops, vertical=True):
    w, h = alpha.size
    n = h if vertical else w
    xs = np.linspace(0, 1, n)
    col = np.stack([np.interp(xs, [p for p, _ in stops], [c[i] for _, c in stops]) for i in range(3)], -1)
    arr = np.repeat(col[:, None], w, 1) if vertical else np.repeat(col[None], h, 0)
    im = Image.fromarray(arr.astype("uint8"), "RGB").convert("RGBA")
    im.putalpha(alpha)
    return im


def sky_lantern():
    s = Shape(120, 160)
    s.poly([(30, 34), (90, 34), (102, 70), (84, 140), (36, 140), (18, 70)]); s.dot(60, 44, 34); s.soft(3)
    body = gradient(s.image(), [(0, (214, 84, 30)), (0.45, (255, 150, 52)), (0.85, (255, 226, 140)), (1, (255, 244, 205))])
    rib = Shape(120, 160)
    for x in (42, 60, 78):
        rib.curve((60, 12), (60 + (x - 60) * 1.9, 70), (x, 140), 0.7, 0.7, 70)
    shade = Image.new("RGBA", body.size, (120, 30, 10, 0)); shade.putalpha(ImageChops.multiply(rib.image(), s.image()))
    return Image.alpha_composite(body, shade)


def red_lantern():
    s = Shape(150, 230)
    s.d.ellipse([12 * SS, 40 * SS, 138 * SS, 142 * SS], fill=255)
    body = gradient(s.image(), [(0, (120, 8, 14)), (0.3, (226, 38, 30)), (0.45, (255, 96, 52)), (0.62, (190, 18, 22)), (1, (110, 6, 12))])
    gold = Shape(150, 230)
    for x in (30, 50, 75, 100, 120):
        gold.curve((75 + (x - 75) * 0.45, 40), (75 + (x - 75) * 1.55, 91), (75 + (x - 75) * 0.45, 142), 0.8, 0.8, 130)
    gold.poly([(46, 34), (104, 34), (108, 46), (42, 46)]); gold.poly([(42, 136), (108, 136), (104, 148), (46, 148)])
    gold.limb([(75, 0), (75, 34)], [1.2, 1.2]); gold.limb([(75, 148), (75, 162)], [1.6, 1.6]); gold.dot(75, 164, 6)
    for x in range(65, 86, 3):
        gold.limb([(x, 168), (x + (x - 75) * 0.3, 222)], [1.1, 0.8])
    g = Image.new("RGBA", body.size, (255, 200, 92, 0)); g.putalpha(gold.image())
    return Image.alpha_composite(body, g)


def krathong():
    leaf, petal, flame = Shape(200, 170), Shape(200, 170), Shape(200, 170)
    for ring, n, y, L, W in ((0, 13, 138, 40, 88), (1, 11, 128, 38, 74)):
        for i in range(n):
            k = i / (n - 1) * 2 - 1
            x = 100 + k * W
            leaf.poly([(x - 11, y), (x + 11, y), (x + k * 16, y - L * (1 - 0.35 * abs(k)))], 255 if ring == 0 else 190)
    leaf.d.ellipse([12 * SS, 122 * SS, 188 * SS, 158 * SS], fill=255)
    for i in range(9):
        a = math.pi * (1 + i / 8)
        petal.poly([(100, 118), (100 + 46 * math.cos(a) - 6, 112 + 34 * math.sin(a)), (100 + 54 * math.cos(a), 108 + 46 * math.sin(a)), (100 + 46 * math.cos(a) + 6, 112 + 34 * math.sin(a))], 200 + 55 * (i % 2))
    for x, h in ((100, 52), (84, 66), (116, 66)):
        flame.limb([(x, 100), (x, h)], [2.2, 2.2], 210)
        flame.poly([(x - 4, h - 4), (x + 4, h - 4), (x, h - 20)]); flame.dot(x, h - 5, 4)
    im = Image.new("RGBA", (200, 170), (0, 0, 0, 0))
    for sh, c in ((leaf, (38, 98, 62)), (petal, (240, 122, 168)), (flame, (255, 226, 150))):
        l = Image.new("RGBA", im.size, c + (0,)); l.putalpha(sh.image()); im = Image.alpha_composite(im, l)
    return im


def burst(color, seed):
    n = 420
    yy, xx = np.mgrid[0:n, 0:n]
    img = np.zeros((n, n))
    rng = random.Random(seed)
    for i in range(46):
        a = i / 46 * 2 * math.pi + rng.uniform(-0.05, 0.05)
        L = rng.uniform(0.62, 0.95) * n / 2
        for j in range(70):
            k = j / 69
            x, y = n / 2 + L * k * math.cos(a), n / 2 + L * k * math.sin(a) + 22 * k * k
            r = 0.7 + 1.5 * k**3
            x0, x1, y0, y1 = int(x - 7), int(x + 8), int(y - 7), int(y + 8)
            if x0 < 0 or y0 < 0 or x1 > n or y1 > n:
                continue
            g = np.exp(-((xx[y0:y1, x0:x1] - x) ** 2 + (yy[y0:y1, x0:x1] - y) ** 2) / (2 * r * r))
            img[y0:y1, x0:x1] = np.maximum(img[y0:y1, x0:x1], g * (0.12 + 0.88 * k**1.4))
    hot = (img**3)[..., None]
    rgb = np.array(color) * (1 - hot) + np.array([255, 250, 235]) * hot
    return Image.fromarray(np.dstack([rgb, img * 255]).clip(0, 255).astype("uint8"), "RGBA")


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    night = (13, 16, 38)
    save("reindeer", strip([reindeer(i / 8) for i in range(8)]), (22, 18, 34))
    save("sleigh", sleigh(), (22, 18, 34))
    save("palm-a", palm(3, 58), (26, 10, 34))
    save("palm-b", palm(8, -40), (26, 10, 34))
    save("island", island(11), (74, 28, 78))
    save("boat", boat(), (38, 14, 46))
    save("pines-far", pines(1200, 170, 7, 90, 34, 70), (58, 82, 122))
    save("pines-near", pines(1200, 210, 15, 46, 70, 130), (20, 32, 62))
    save("bat", strip([bat(f) for f in (1, 0.3, -0.6, 0.3)]), (12, 6, 20))
    save("bare-tree", bare_tree(), (12, 6, 20))
    save("temples", temples(), (30, 18, 50))
    save_rgba("skyline", skyline())
    save_rgba("sky-lantern", sky_lantern())
    save_rgba("red-lantern", red_lantern())
    save_rgba("krathong", krathong())
    save_rgba("burst-gold", burst((255, 178, 72), 1), 60)
    save_rgba("burst-rose", burst((255, 84, 130), 2), 60)
    save_rgba("burst-sea", burst((92, 214, 255), 3), 60)
