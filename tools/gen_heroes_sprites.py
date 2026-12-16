#!/usr/bin/env python3
"""Генератор аніме-спрайтів (cel-shading, 4bpp індексовані) для гри HEROES.

Запуск:
    python3 tools/gen_heroes_sprites.py                 # -> games/heroes/src/sprites.rs
    python3 tools/gen_heroes_sprites.py --preview p.png # + прев'ю-лист у PNG

Формат спрайта: w×h, палітра з 16 кольорів RGB565 (0 — прозорий), пікселі — 4 bpp
(два пікселі на байт, молодший нібл — лівий). Усе генерується детерміновано (без rand).
"""
import sys
import os
import zlib
import struct

# ── Палітра ──────────────────────────────────────────────────────────────────

OUTLINE = 1
SKIN = 2
SKIN_SH = 3
HAIR = 4
HAIR_LT = 5
HAIR_SH = 6
CLOTH = 7
CLOTH_SH = 8
CLOTH_LT = 9
ACCENT = 10
METAL = 11
WEAPON = 12
IRIS = 13
WHITE = 14
RIM = 15


class Canvas:
    def __init__(self, w, h):
        self.w = w
        self.h = h
        self.px = [0] * (w * h)

    def inb(self, x, y):
        return 0 <= x < self.w and 0 <= y < self.h

    def p(self, x, y, c):
        if self.inb(x, y):
            self.px[y * self.w + x] = c

    def g(self, x, y):
        if self.inb(x, y):
            return self.px[y * self.w + x]
        return 0

    def rect(self, x0, y0, x1, y1, c):
        for y in range(min(y0, y1), max(y0, y1) + 1):
            for x in range(min(x0, x1), max(x0, x1) + 1):
                self.p(x, y, c)

    def ell(self, cx, cy, rx, ry, c, only=None):
        if rx <= 0 or ry <= 0:
            return
        for y in range(int(cy - ry), int(cy + ry) + 1):
            for x in range(int(cx - rx), int(cx + rx) + 1):
                dx = (x - cx) / rx
                dy = (y - cy) / ry
                if dx * dx + dy * dy <= 1.0:
                    if only is None or only(x, y, dx, dy):
                        self.p(x, y, c)

    def line(self, x0, y0, x1, y1, c):
        dx = abs(x1 - x0)
        dy = abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx - dy
        x, y = x0, y0
        while True:
            self.p(x, y, c)
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 > -dy:
                err -= dy
                x += sx
            if e2 < dx:
                err += dx
                y += sy

    def outline(self, col=OUTLINE):
        add = []
        for y in range(self.h):
            for x in range(self.w):
                if self.px[y * self.w + x] != 0:
                    continue
                for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, ny = x + dx, y + dy
                    if self.inb(nx, ny) and self.px[ny * self.w + nx] != 0:
                        add.append((nx, ny))
                        break
        for x, y in add:
            self.px[y * self.w + x] = col

    def darken(self, mapping):
        for i, c in enumerate(self.px):
            self.px[i] = mapping.get(c, c)

    def copy(self):
        c = Canvas(self.w, self.h)
        c.px = list(self.px)
        return c

    def paste(self, other, ox, oy):
        for y in range(other.h):
            for x in range(other.w):
                c = other.px[y * other.w + x]
                if c:
                    self.p(x + ox, y + oy, c)


# ── Персонажі ────────────────────────────────────────────────────────────────

CHARS = [
    dict(
        name="SKIRM",
        hair=("twin", (236, 108, 140), (255, 178, 198), (176, 62, 104)),
        cloth=((58, 66, 96), (32, 38, 60), (108, 120, 156)),
        accent=(244, 198, 78),
        weapon="daggers",
        iris=(86, 206, 224),
        cape=False,
        skin=(252, 224, 200),
    ),
    dict(
        name="PIKE",
        hair=("short", (86, 110, 168), (140, 172, 220), (48, 64, 108)),
        cloth=((70, 118, 96), (38, 70, 56), (124, 176, 146)),
        accent=(214, 172, 92),
        weapon="spear",
        iris=(120, 204, 160),
        cape=False,
        skin=(250, 220, 194),
    ),
    dict(
        name="ARCH",
        hair=("long", (242, 208, 118), (255, 238, 176), (190, 148, 66)),
        cloth=((72, 128, 84), (40, 78, 50), (124, 184, 128)),
        accent=(226, 186, 96),
        weapon="bow",
        iris=(96, 190, 120),
        cape=False,
        skin=(252, 226, 202),
    ),
    dict(
        name="PRIEST",
        hair=("bob", (244, 242, 250), (255, 255, 255), (186, 190, 222)),
        cloth=((232, 232, 244), (168, 176, 208), (255, 255, 255)),
        accent=(244, 204, 98),
        weapon="staff",
        iris=(120, 172, 250),
        cape=True,
        skin=(252, 226, 204),
    ),
    dict(
        name="KNIGHT",
        hair=("long", (250, 216, 132), (255, 238, 180), (198, 154, 70)),
        cloth=((86, 122, 178), (44, 68, 114), (150, 186, 232)),
        accent=(246, 204, 90),
        weapon="sword",
        iris=(90, 170, 240),
        cape=True,
        skin=(252, 224, 200),
    ),
    dict(
        name="MAGE",
        hair=("long", (158, 116, 226), (200, 170, 255), (98, 64, 162)),
        cloth=((94, 62, 140), (52, 32, 86), (152, 118, 210)),
        accent=(244, 204, 96),
        weapon="orb",
        iris=(238, 152, 252),
        cape=True,
        skin=(250, 222, 202),
    ),
    dict(
        name="GUARD",
        hair=("helm", (150, 154, 166), (196, 200, 212), (92, 96, 110)),
        cloth=((110, 112, 124), (62, 64, 76), (164, 168, 182)),
        accent=(212, 176, 96),
        weapon="mace",
        iris=(230, 196, 140),
        cape=False,
        skin=(228, 206, 190),
    ),
    dict(
        name="DRAKE",
        hair=("spiky", (226, 96, 62), (255, 158, 96), (166, 52, 40)),
        cloth=((150, 58, 52), (92, 32, 34), (206, 112, 80)),
        accent=(250, 208, 92),
        weapon="claws",
        iris=(255, 216, 96),
        cape=True,
        skin=(246, 214, 186),
    ),
]


def base_palette(spec):
    hair, hair_lt, hair_sh = spec["hair"][1], spec["hair"][2], spec["hair"][3]
    cloth, cloth_sh, cloth_lt = spec["cloth"]
    accent = spec["accent"]
    iris = spec["iris"]
    return [
        (10, 10, 14),          # 0 transparent (не малюється)
        (30, 24, 44),          # 1 outline
        spec["skin"],          # 2 skin
        (214, 168, 148),       # 3 skin shade
        hair,                  # 4
        hair_lt,               # 5
        hair_sh,               # 6
        cloth,                 # 7
        cloth_sh,              # 8
        cloth_lt,              # 9
        accent,                # 10
        (220, 226, 240),       # 11 metal / bright
        (168, 176, 214),       # 12 weapon (нейтральний; перекриваємо)
        iris,                  # 13
        (252, 252, 252),       # 14 white
        (255, 232, 190),       # 15 rim light
    ]


def unit_palette(spec):
    pal = base_palette(spec)
    wmap = {
        "daggers": (206, 212, 228),
        "spear": (188, 196, 220),
        "bow": (196, 152, 92),
        "staff": (244, 206, 110),
        "sword": (214, 222, 240),
        "orb": (206, 150, 246),
        "mace": (200, 206, 220),
        "claws": (244, 180, 120),
    }
    pal[12] = wmap.get(spec["weapon"], (200, 200, 210))
    return pal


# ── Юніт 26×34: idle / attack / down ─────────────────────────────────────────

def draw_hair_back(c, spec):
    style = spec["hair"][0]
    if style == "long":
        c.ell(13, 15, 9, 9, HAIR_SH)
        c.rect(5, 14, 20, 21, HAIR_SH)
    elif style == "twin":
        c.ell(4, 15, 2.6, 6, HAIR)
        c.ell(22, 15, 2.6, 6, HAIR)
        c.rect(3, 15, 4, 20, HAIR_SH)
    elif style == "bob":
        c.rect(5, 10, 20, 15, HAIR_SH)


def draw_hair_front(c, spec):
    style = spec["hair"][0]
    if style == "spiky":
        for sx, sy in ((8, 6), (11, 4), (14, 3), (17, 4), (20, 6)):
            c.ell(sx, sy, 1.8, 2.2, HAIR)
        c.ell(13, 9, 7.4, 5.2, HAIR)
        c.ell(11, 7, 3.4, 2.0, HAIR_LT)
    elif style == "helm":
        c.ell(13, 9, 7.6, 6.4, CLOTH_SH)
        c.ell(13, 8.4, 7.0, 5.2, CLOTH)
        c.rect(6, 11, 19, 11, ACCENT)
        c.rect(12, 2, 14, 6, ACCENT)
        c.ell(11, 6, 2.4, 1.4, CLOTH_LT)
    else:
        c.ell(13, 9, 7.4, 5.4, HAIR)
        c.ell(10.4, 6.8, 3.2, 1.8, HAIR_LT)
        # чубчик / пасма
        c.p(7, 11, HAIR)
        c.p(8, 11, HAIR_LT)
        c.p(18, 11, HAIR)
        c.p(19, 10, HAIR_SH)
    if style in ("bob", "long", "twin"):
        c.rect(5, 10, 6, 15, HAIR)
        c.rect(19, 10, 20, 15, HAIR)
        c.rect(5, 13, 5, 15, HAIR_SH)
        c.rect(20, 13, 20, 15, HAIR_SH)


def draw_unit_idle(spec):
    c = Canvas(26, 34)
    if spec["cape"]:
        c.ell(13, 27, 9, 5, CLOTH_SH)
        c.rect(5, 23, 20, 30, CLOTH_SH)
    # чоботи
    c.rect(8, 29, 11, 32, CLOTH_SH)
    c.rect(14, 29, 17, 32, CLOTH_SH)
    c.rect(8, 29, 9, 29, CLOTH)
    c.rect(14, 29, 15, 29, CLOTH)
    # спідниця/тіло (трапеція)
    for y in range(21, 30):
        half = 2 + (y - 21) * 0.55
        x0 = int(round(13 - half))
        x1 = int(round(13 + half)) - 1
        for x in range(x0, x1 + 1):
            t = (x - x0) / max(1, (x1 - x0))
            if t > 0.62:
                col = CLOTH_SH
            elif t > 0.5:
                col = CLOTH
            elif t < 0.2:
                col = CLOTH_LT
            else:
                col = CLOTH
            c.p(x, y, col)
    # пояс
    c.rect(10, 25, 15, 25, ACCENT)
    c.p(12, 25, METAL)
    # плечі
    c.rect(10, 19, 15, 21, CLOTH)
    c.rect(14, 19, 15, 21, CLOTH_SH)
    c.p(10, 19, CLOTH_LT)
    # руки (ліва — за спиною / опущена)
    c.rect(7, 21, 8, 26, CLOTH)
    c.rect(7, 23, 8, 26, CLOTH_SH)
    c.rect(7, 27, 8, 27, SKIN)
    c.rect(17, 21, 18, 26, CLOTH)
    c.rect(17, 27, 18, 27, SKIN)
    # голова
    c.ell(13, 11, 6.8, 6.4, SKIN)
    c.ell(13, 11, 6.8, 6.4, SKIN_SH, only=lambda x, y, dx, dy: dx > 0.45 and dy > -0.2)
    c.ell(13, 11, 6.8, 6.4, SKIN, only=lambda x, y, dx, dy: dx <= 0.45 or dy <= -0.2)
    draw_hair_back(c, spec)
    # голова ще раз, щоб волосся ззаду було позаду (back hair вже під), малюємо лице
    c.ell(13, 11, 6.4, 6.0, SKIN)
    c.ell(13, 11, 6.4, 6.0, SKIN_SH, only=lambda x, y, dx, dy: dx > 0.5 and dy > -0.2)
    c.ell(13, 11, 6.4, 6.0, SKIN, only=lambda x, y, dx, dy: dx <= 0.5 or dy <= -0.2)
    draw_hair_front(c, spec)
    # очі (аніме: 2×2 із бліком)
    c.rect(9, 11, 10, 12, IRIS)
    c.p(9, 11, WHITE)
    c.rect(15, 11, 16, 12, IRIS)
    c.p(15, 11, WHITE)
    # рот / рум'янець
    c.p(13, 15, SKIN_SH)
    c.p(8, 14, SKIN_SH)
    c.p(18, 14, SKIN_SH)
    draw_weapon(c, spec, attack=False)
    # rim light по верхньому лівому краю голови
    rim_light(c)
    c.outline(OUTLINE)
    return c


def draw_weapon(c, spec, attack=False):
    w = spec["weapon"]
    if w == "daggers":
        c.rect(21, 21, 22, 26, WEAPON)
        c.p(21, 21, WHITE)
        c.p(21, 27, ACCENT)
        c.rect(19, 20, 20, 24, WEAPON)
        c.p(19, 20, WHITE)
        c.p(20, 25, ACCENT)
    elif w == "spear":
        c.rect(21, 6, 21, 31, ACCENT)
        c.rect(21, 2, 22, 6, WEAPON)
        c.p(21, 2, WHITE)
    elif w == "bow":
        for y in range(8, 27):
            t = (y - 17) / 9.0
            x = 20 + int(round(4.2 * (1 - t * t)))
            c.p(x, y, ACCENT)
            c.p(x - 1, y, WEAPON if y % 3 == 0 else ACCENT)
        c.line(20, 8, 20, 26, WHITE)
        c.rect(17, 16, 18, 18, SKIN)
    elif w == "staff":
        c.rect(21, 8, 21, 31, ACCENT)
        c.ell(21, 6, 2.8, 2.8, WEAPON)
        c.p(20, 5, WHITE)
        c.p(22, 7, IRIS)
    elif w == "sword":
        c.rect(21, 9, 22, 23, WEAPON)
        c.rect(21, 9, 21, 23, WHITE)
        c.rect(19, 24, 24, 24, ACCENT)
        c.rect(21, 25, 22, 28, ACCENT)
        c.p(21, 28, CLOTH_SH)
    elif w == "orb":
        c.ell(22, 17, 3.4, 3.4, WEAPON)
        c.p(21, 15, WHITE)
        c.p(23, 18, IRIS)
        c.p(20, 19, HAIR_SH)
    elif w == "mace":
        c.rect(21, 12, 21, 30, ACCENT)
        c.ell(21, 10, 3.0, 3.0, WEAPON)
        c.p(20, 9, WHITE)
        c.p(22, 11, CLOTH_SH)
    elif w == "claws":
        for i in range(3):
            c.line(20 + i, 21, 23 + i, 26, WEAPON)
            c.p(23 + i, 26, WHITE)
    if attack:
        # дуга удару
        for k in range(9):
            a = -0.9 + k * 0.24
            import math
            x = int(round(20 + 5.5 * math.cos(a)))
            y = int(round(17 + 8.5 * math.sin(a)))
            c.p(x, y, WHITE)
            c.p(x + 1, y, METAL)
            c.p(x - 1, y, WEAPON)


def rim_light(c):
    """Тепле ребро по верхньому-лівому краю силуету (аніме-кіно-світло)."""
    add = []
    for y in range(1, c.h):
        for x in range(1, c.w):
            cur = c.px[y * c.w + x]
            if cur == 0:
                continue
            up = c.px[(y - 1) * c.w + x]
            if up == 0 and (cur in (HAIR, HAIR_LT, CLOTH, METAL, SKIN)):
                add.append((x, y))
    for x, y in add:
        # лише верхня частина (голова/плечі) і не надто яскраве
        if y < 24:
            c.p(x, y, RIM)


def draw_unit_attack(spec):
    base = draw_unit_idle(spec)
    c = Canvas(26, 34)
    # легкий нахил вперед: зсув верхньої половини на 1 px вправо
    for y in range(34):
        for x in range(26):
            col = base.px[y * 26 + x]
            if col == 0:
                continue
            ox = 1 if (y < 20 and x < 24) else 0
            c.p(x + ox, y, col)
    # перемалювати дугу удару вже без outline
    draw_weapon(c, spec, attack=True)
    c.outline(OUTLINE)
    return c


def draw_unit_down(spec):
    c = Canvas(26, 34)
    # розпластане тіло + голова з хрестиками
    c.ell(13, 31, 10, 3.2, CLOTH_SH)
    c.ell(13, 30, 9, 2.4, CLOTH)
    c.rect(3, 30, 5, 32, CLOTH_SH)
    c.ell(19, 28, 4.0, 4.0, HAIR_SH)
    c.ell(19, 29, 3.0, 2.8, SKIN_SH)
    c.p(18, 28, WHITE)
    c.p(20, 28, WHITE)
    c.p(19, 27, WHITE)
    c.p(18, 30, HAIR_SH)
    c.p(20, 30, HAIR_SH)
    # зброя поруч
    c.line(4, 27, 9, 24, WEAPON)
    c.p(9, 24, WHITE)
    rim_light(c)
    c.outline(OUTLINE)
    return c


# ── Портрет 44×44 ────────────────────────────────────────────────────────────

def draw_portrait(spec):
    style = spec["hair"][0]
    c = Canvas(44, 44)
    # плечі
    for y in range(36, 44):
        half = 9 + (y - 36) * 0.9
        x0 = int(round(22 - half))
        x1 = int(round(22 + half)) - 1
        for x in range(max(0, x0), min(43, x1) + 1):
            col = CLOTH_SH if (x - 22) > 2 else (CLOTH_LT if (x - 22) < -6 else CLOTH)
            c.p(x, y, col)
    c.rect(14, 36, 29, 37, ACCENT)
    c.p(21, 37, METAL)
    # шия
    c.rect(19, 32, 25, 37, SKIN_SH)
    # волосся ззаду
    if style in ("long", "bob", "twin"):
        c.ell(22, 22, 17, 18, HAIR_SH)
        c.rect(4, 20, 39, 40, HAIR_SH)
    if style == "twin":
        c.ell(4, 26, 4.5, 10, HAIR)
        c.ell(40, 26, 4.5, 10, HAIR)
        c.ell(4, 30, 3.0, 4.0, HAIR_SH)
        c.ell(40, 30, 3.0, 4.0, HAIR_SH)
    # голова (обличчя)
    c.ell(22, 22, 14.5, 15.5, SKIN)
    # тінь на правій частині + під підборіддям
    c.ell(22, 22, 14.5, 15.5, SKIN_SH, only=lambda x, y, dx, dy: dx > 0.52 and dy > -0.4)
    c.ell(22, 22, 14.5, 15.5, SKIN_SH, only=lambda x, y, dx, dy: dy > 0.86)
    # волосся спереду
    if style == "spiky":
        for sx, sy, rx, ry in ((14, 8, 4, 5), (20, 5, 4.5, 5.5), (27, 5, 4.5, 5.5), (33, 8, 4, 5)):
            c.ell(sx, sy, rx, ry, HAIR)
    if style == "helm":
        c.ell(22, 15, 16, 13, CLOTH_SH)
        c.ell(22, 14, 15, 11.5, CLOTH)
        c.ell(15, 11, 7, 4, CLOTH_LT)
        c.rect(7, 18, 37, 20, ACCENT)
        c.rect(20, 2, 24, 12, ACCENT)
        c.rect(21, 3, 22, 11, METAL)
    else:
        c.ell(22, 15, 16, 12.5, HAIR, only=lambda x, y, dx, dy: dy < 0.35 or (abs(dx) > 0.7))
        c.ell(15, 10, 8, 4.5, HAIR_LT, only=lambda x, y, dx, dy: dy < 0.2)
        # пасма на лобі
        for i, (fx, fy) in enumerate(((11, 24), (15, 25), (19, 23), (23, 25), (27, 24), (31, 25), (35, 23))):
            c.p(fx, fy, HAIR if i % 2 == 0 else HAIR_SH)
            c.p(fx, fy - 1, HAIR)
            c.p(fx, fy - 2, HAIR)
    if style in ("bob", "long", "twin"):
        c.rect(4, 16, 8, 34, HAIR)
        c.rect(36, 16, 40, 34, HAIR)
        c.rect(5, 26, 8, 34, HAIR_SH)
        c.rect(36, 26, 39, 34, HAIR_SH)
        c.rect(5, 18, 6, 24, HAIR_LT)
    # очі
    for ex in (12, 25):
        # вія (біла частина)
        c.rect(ex, 23, ex + 6, 30, WHITE)
        # райдужка
        c.ell(ex + 3.2, 27.2, 2.8, 3.6, IRIS)
        # верхня тінь райдужки
        c.ell(ex + 3.2, 25.4, 2.8, 1.6, HAIR_SH)
        c.ell(ex + 2.2, 28.4, 1.6, 1.4, WHITE)  # нижній блік
        c.rect(ex + 1, 24, ex + 2, 25, WHITE)   # головний блік
        # вії
        c.rect(ex - 1, 22, ex + 7, 22, OUTLINE)
        c.p(ex - 1, 21, OUTLINE)
        c.rect(ex, 30, ex + 6, 30, OUTLINE)
        # брова
        c.rect(ex - 1, 19, ex + 6, 19, HAIR_SH)
    # ніс / рот / рум'янець
    c.p(22, 31, SKIN_SH)
    c.p(21, 35, SKIN_SH)
    c.p(22, 35, SKIN_SH)
    c.p(23, 35, SKIN_SH)
    c.rect(9, 31, 11, 32, SKIN_SH)
    c.rect(32, 31, 34, 32, SKIN_SH)
    rim_light(c)
    c.outline(OUTLINE)
    return c


def draw_mini(spec):
    style = spec["hair"][0]
    c = Canvas(20, 20)
    # плечі
    c.rect(3, 17, 16, 19, CLOTH)
    c.rect(12, 17, 16, 19, CLOTH_SH)
    c.rect(7, 16, 12, 17, ACCENT)
    # волосся ззаду
    if style in ("long", "bob", "twin"):
        c.ell(10, 10, 9, 9, HAIR_SH)
    if style == "twin":
        c.ell(1.5, 12, 2.0, 4.0, HAIR)
        c.ell(18.5, 12, 2.0, 4.0, HAIR)
    # голова
    c.ell(10, 10, 7.2, 7.6, SKIN)
    c.ell(10, 10, 7.2, 7.6, SKIN_SH, only=lambda x, y, dx, dy: dx > 0.55 and dy > -0.3)
    # волосся
    if style == "spiky":
        c.ell(5, 5, 2, 2.4, HAIR)
        c.ell(10, 3, 2, 2.6, HAIR)
        c.ell(15, 5, 2, 2.4, HAIR)
    if style == "helm":
        c.ell(10, 7, 8.2, 6.4, CLOTH_SH)
        c.ell(10, 7, 7.4, 5.4, CLOTH)
        c.rect(3, 9, 17, 9, ACCENT)
        c.rect(9, 1, 11, 4, ACCENT)
    else:
        c.ell(10, 7, 8.0, 6.0, HAIR, only=lambda x, y, dx, dy: dy < 0.3 or abs(dx) > 0.72)
        c.ell(7, 5, 3.0, 1.6, HAIR_LT)
    if style in ("bob", "long", "twin"):
        c.rect(2, 8, 3, 15, HAIR)
        c.rect(17, 8, 18, 15, HAIR)
    # очі 2×2
    c.rect(6, 10, 7, 11, IRIS)
    c.p(6, 10, WHITE)
    c.rect(12, 10, 13, 11, IRIS)
    c.p(12, 10, WHITE)
    c.p(10, 14, SKIN_SH)
    rim_light(c)
    c.outline(OUTLINE)
    return c


# ── Тайли 32×32 ──────────────────────────────────────────────────────────────

TILE_PAL = [
    (10, 10, 14),
    (34, 66, 40),      # 1 dark accent
    (78, 142, 68),     # 2 grass base
    (66, 126, 60),     # 3 grass dark
    (104, 172, 86),    # 4 grass light
    (198, 176, 122),   # 5 path base
    (170, 148, 100),   # 6 path dark
    (214, 196, 146),   # 7 path light
    (156, 158, 168),   # 8 stone base
    (110, 112, 126),   # 9 stone dark
    (188, 190, 202),   # 10 stone light
    (40, 100, 52),     # 11 bush dark
    (64, 138, 72),     # 12 bush light
    (126, 126, 140),   # 13 rock base
    (86, 86, 102),     # 14 rock dark
    (168, 170, 184),   # 15 rock light
]


def tw(x, y, seed=0):
    v = (x * 73856093) ^ (y * 19349663) ^ (seed * 83492791)
    v = (v ^ (v >> 13)) * 1274126177 & 0xFFFFFFFF
    v ^= v >> 16
    return v


def tile_base_grass(c):
    for y in range(32):
        for x in range(32):
            h = tw(x, y, 1)
            if h % 11 == 0:
                c.p(x, y, 3)
            elif h % 17 == 0:
                c.p(x, y, 4)
            else:
                c.p(x, y, 2)
    # травинки
    for i in range(10):
        h = tw(i, 0, 7)
        x = h % 30 + 1
        y = (h >> 8) % 29 + 2
        c.p(x, y, 4)
        c.p(x, y + 1, 3)
        c.p(x + 1, y, 4)


def make_tile(kind):
    c = Canvas(32, 32)
    if kind == 0:  # трава
        tile_base_grass(c)
        return c, TILE_PAL
    if kind == 1:  # стежка
        for y in range(32):
            for x in range(32):
                h = tw(x, y, 2)
                if h % 13 == 0:
                    c.p(x, y, 6)
                elif h % 19 == 0:
                    c.p(x, y, 7)
                else:
                    c.p(x, y, 5)
        for i in range(6):
            h = tw(i, 3, 9)
            c.p(h % 28 + 2, (h >> 7) % 28 + 2, 7)
            c.p(h % 27 + 3, (h >> 11) % 28 + 3, 6)
        return c, TILE_PAL
    if kind == 2:  # каміння (висота +20% DEF)
        for y in range(32):
            for x in range(32):
                row = y // 8
                off = (row % 2) * 8
                bx = (x + off) % 16
                by = y % 8
                if by == 0 or bx == 0:
                    c.p(x, y, 9)
                elif by == 1 or bx == 1:
                    c.p(x, y, 10)
                elif by == 7 or bx == 15:
                    c.p(x, y, 9)
                else:
                    c.p(x, y, 8 if tw(x, y, 4) % 7 else 8)
        # рамка-фаска
        for x in range(32):
            c.p(x, 0, 9)
            c.p(x, 31, 9)
        for y in range(32):
            c.p(0, y, 9)
            c.p(31, y, 9)
        return c, TILE_PAL
    if kind == 3:  # кущі
        tile_base_grass(c)
        for cx, cy, rx, ry in ((9, 20, 7, 6), (22, 21, 7, 6), (15, 12, 7, 6)):
            c.ell(cx, cy, rx, ry, 11)
            c.ell(cx - 1.5, cy - 1.8, rx * 0.6, ry * 0.55, 12)
            c.ell(cx + 1, cy + 2, rx * 0.7, ry * 0.5, 11, only=lambda x, y, dx, dy: dy > 0.2)
        return c, TILE_PAL
    if kind == 4:  # скеля
        tile_base_grass(c)
        c.ell(16, 21, 13, 9, 14)
        c.ell(15, 19, 12, 8, 13)
        c.ell(11, 15, 7, 4.5, 15)
        c.ell(21, 24, 8, 4, 14)
        # тріщина
        c.line(14, 16, 18, 25, 14)
        c.line(18, 25, 21, 20, 14)
        return c, TILE_PAL
    if kind == 5:  # вода
        # палітра води: 1 deep, 2 mid, 3 light (решта слотів — як у TILE_PAL)
        deep, mid, light = 1, 2, 3
        for y in range(32):
            for x in range(32):
                v = (x + (y // 3) * 5) % 16
                h = tw(x // 2, y, 5)
                if v < 2 and (y % 4) in (1, 2):
                    c.p(x, y, light)
                elif h % 9 == 0:
                    c.p(x, y, deep)
                else:
                    c.p(x, y, mid)
        for yy in (5, 13, 21, 29):
            for x in range(3, 27):
                if (x + yy) % 7 < 3:
                    c.p(x, yy, light)
        return c, [(10, 10, 14), (30, 78, 150), (50, 116, 190), (96, 160, 224)] + TILE_PAL[4:]
    return c, TILE_PAL


def make_overlay(color):
    c = Canvas(32, 32)
    for y in range(32):
        for x in range(32):
            edge = x == 0 or y == 0 or x == 31 or y == 31
            if edge:
                c.p(x, y, 1)
            elif (x + y) % 2 == 0:
                c.p(x, y, 1)
    pal = [(0, 0, 0), color] + [(0, 0, 0)] * 14
    return c, pal


# ── Експорт у Rust і PNG ─────────────────────────────────────────────────────

PAL_SLOT = None  # у Rust палітра — 16 u16 RGB565


def rgb565(r, g, b):
    return ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)


def pack4(c):
    out = bytearray()
    px = c.px
    for i in range(0, len(px), 2):
        a = px[i] & 0xF
        b = px[i + 1] & 0xF if i + 1 < len(px) else 0
        out.append(a | (b << 4))
    return bytes(out)


def rust_str(b):
    return '"' + "".join("\\x%02x" % v for v in b) + '"'


def emit_sprite(name, c, pal):
    p16 = [rgb565(*pal[i]) if i < len(pal) else 0 for i in range(16)]
    data = pack4(c)
    s = "pub static %s_PX: [u8; %d] = *b%s;\n" % (name, len(data), rust_str(data))
    s += "pub const %s: Sprite = Sprite { w: %d, h: %d, pal: [%s], px: &%s_PX };\n" % (
        name, c.w, c.h, ", ".join("0x%04X" % v for v in p16), name)
    return s


def png_write(path, w, h, pixels):
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        for x in range(w):
            r, g, b = pixels[y * w + x]
            raw += bytes((r, g, b))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    out = b"\x89PNG\r\n\x1a\n"
    out += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    out += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    out += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(out)


def main():
    preview = None
    out_path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "games", "heroes", "src", "sprites.rs")
    args = sys.argv[1:]
    i = 0
    while i < len(args):
        if args[i] == "--preview":
            preview = args[i + 1]
            i += 2
        elif args[i] == "--out":
            out_path = args[i + 1]
            i += 2
        else:
            i += 1

    sprites = []  # (name, canvas, pal)

    for idx, spec in enumerate(CHARS):
        pal = unit_palette(spec)
        idle = draw_unit_idle(spec)
        att = draw_unit_attack(spec)
        down = draw_unit_down(spec)
        sprites.append(("%s_IDLE" % spec["name"], idle, pal))
        sprites.append(("%s_ATK" % spec["name"], att, pal))
        sprites.append(("%s_DOWN" % spec["name"], down, pal))
        sprites.append(("%s_PORTRAIT" % spec["name"], draw_portrait(spec), pal))
        sprites.append(("%s_MINI" % spec["name"], draw_mini(spec), pal))

    tile_names = ["TILE_GRASS", "TILE_PATH", "TILE_STONE", "TILE_BUSH", "TILE_ROCK", "TILE_WATER"]
    for k, nm in enumerate(tile_names):
        c, pal = make_tile(k)
        sprites.append((nm, c, pal))

    for k, (nm, col) in enumerate((("OVL_REACH", (72, 214, 120)), ("OVL_ATTACK", (236, 84, 84)),
                                   ("OVL_MOVEATK", (250, 196, 64)), ("OVL_SELECT", (96, 216, 244)))):
        c, pal = make_overlay(col)
        sprites.append((nm, c, pal))

    # ефекти: дуга удару (40×40, 2 кадри), спалах (32×32), стріла (16×6)
    # (генеруються тут, щоб усе було в одному файлі)

    if preview:
        # прев'ю-лист ×4: юніти (idle, atk, down) + портрет + міні + тайли + оверлеї
        S = 4
        cell_w = (26 + 26 + 26 + 44 + 20 + 10) * S
        cell_h = 46 * S
        sheet_w = cell_w
        sheet_h = len(CHARS) * cell_h + 40 * S
        pix = [(24, 28, 40)] * (sheet_w * sheet_h)

        def blit(c, ox, oy, pal, scale=1):
            px0 = ox
            py0 = oy
            for y in range(c.h):
                for x in range(c.w):
                    ci = c.px[y * c.w + x]
                    if ci == 0:
                        continue
                    r, g, b = pal[ci] if ci < len(pal) else (255, 0, 255)
                    for sy in range(scale):
                        for sx in range(scale):
                            px = px0 + x * scale + sx
                            py = py0 + y * scale + sy
                            if 0 <= px < sheet_w and 0 <= py < sheet_h:
                                pix[py * sheet_w + px] = (r, g, b)

        for i, spec in enumerate(CHARS):
            pal = unit_palette(spec)
            y0 = i * cell_h + 4
            blit(draw_unit_idle(spec), 2 * S, y0, pal, S)
            blit(draw_unit_attack(spec), 30 * S, y0, pal, S)
            blit(draw_unit_down(spec), 58 * S, y0, pal, S)
            blit(draw_portrait(spec), 88 * S, y0, pal, S)
            blit(draw_mini(spec), 136 * S, y0, pal, S)
        ty = len(CHARS) * cell_h + 4
        xx = 2
        for k in range(6):
            c, pal = make_tile(k)
            blit(c, xx * S // 2, ty, pal, S // 2)
            xx += 36
        for k, col in enumerate(((72, 214, 120), (236, 84, 84), (250, 196, 64), (96, 216, 244))):
            c, pal = make_overlay(col)
            blit(c, xx * S // 2, ty, pal, S // 2)
            xx += 36
        png_write(preview, sheet_w, sheet_h, pix)
        print("preview ->", preview)

    header = """//! ЗГЕНЕРОВАНО `tools/gen_heroes_sprites.py` — не редагувати вручну.
//!
//! Аніме-спрайти (cel-shading, 4 bpp індексовані): юніти 26×34 (idle/attack/down),
//! портрети 44×44, міні-портрети 20×20, тайли 32×32, оверлеї клітинок 32×32.

pub struct Sprite {
    pub w: u8,
    pub h: u8,
    pub pal: [u16; 16],
    pub px: &'static [u8],
}

/// Піксель спрайта `(x, y)` як індекс палітри (0 — прозорий).
#[inline]
pub fn s_px(s: &Sprite, x: i32, y: i32) -> u8 {
    if x < 0 || y < 0 || x >= s.w as i32 || y >= s.h as i32 {
        return 0;
    }
    let i = (y as usize) * (s.w as usize) + x as usize;
    let b = s.px[i >> 1];
    if i & 1 == 0 {
        b & 0x0F
    } else {
        b >> 4
    }
}

"""
    body = []
    for nm, c, pal in sprites:
        body.append(emit_sprite(nm, c, pal))

    group = []
    for spec in CHARS:
        n = spec["name"]
        group.append(
            "    [%s_IDLE, %s_ATK, %s_DOWN, %s_PORTRAIT, %s_MINI],"
            % (n, n, n, n, n)
        )
    body.append(
        "/// Порядок = `U_*` з game.rs: idle, attack, down, portrait 44×44, mini 20×20.\n"
        "pub const UNIT_SPRITES: [[Sprite; 5]; 8] = [\n" + "\n".join(group) + "\n];\n\n"
    )
    body.append(
        "pub const TILE_SPRITES: [Sprite; 6] = [\n"
        "    TILE_GRASS, TILE_PATH, TILE_STONE, TILE_BUSH, TILE_ROCK, TILE_WATER,\n];\n\n"
        "pub const OVL_SPRITES: [Sprite; 4] = [OVL_REACH, OVL_ATTACK, OVL_MOVEATK, OVL_SELECT];\n"
    )

    with open(out_path, "w") as f:
        f.write(header + "\n".join(body))
    print("wrote", out_path, "(%d sprites)" % len(sprites))


if __name__ == "__main__":
    main()
