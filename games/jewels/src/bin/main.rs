#![no_std]
#![no_main]

use core::fmt::Write;
use cyd_c5_common::{
    Board as HwBoard, SCREEN_H, SCREEN_W, dump_frame_hex, put_px,
    ui::{
        BTN_STD_BG, BTN_STD_BORDER, BtnRect, FontKind, LineBuf, blend_fill, draw_btn,
        draw_demo_btn, draw_exit_btn, elapsed_ms, fill, in_box, rgb, stroke_rect, text,
        text_centered, u32_str,
    },
};
use cyd_game_jewels::game::{
    Board as GemBoard, CELLS as GAME_CELLS, Fall, N as GAME_N, selftest_checks,
};
use embedded_graphics::{pixelcolor::Rgb565, prelude::Point};
use esp_hal::time::Instant;
use esp_println::println;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("JEWELS PANIC: {:?}", info);
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!(
    "0.1.0",
    "cyd-game-jewels",
    "00:00:00",
    "2026-11-12",
    "5.5.6",
    64 * 1024,
    0,
    u16::MAX,
    0
);

const SAVE_FILE: &str = "JEWELS.SAV";

const CELL: i32 = 26;
const GAP: i32 = 2;
const BOARD_X: i32 = 2;
const BOARD_Y: i32 = 7;
const BOARD_SZ: i32 = (GAME_N as i32) * CELL + ((GAME_N as i32) + 1) * GAP; // 226
const PANEL_X: i32 = BOARD_X + BOARD_SZ + 4; // 232
const PANEL_W: i32 = SCREEN_W - PANEL_X; // 88

const BTN_NEW: BtnRect = BtnRect::new(236, 142, 78, 26);
const BTN_DEMO: BtnRect = BtnRect::new(236, 174, 78, 26);
const BTN_EXIT: BtnRect = BtnRect::new(236, 206, 78, 26);

const GEM_R: i32 = 12;

const SWAP_FRAMES: i32 = 5;
const SWAP_MS: u32 = 16;
const FALL_FRAMES: i32 = 5;
const FALL_MS: u32 = 14;
const CLEAR_FRAMES: i32 = 6;
const CLEAR_MS: u32 = 26;

const C_BG: Rgb565 = rgb(8, 10, 20);
const C_BOARD: Rgb565 = rgb(14, 20, 38);
const C_CELL: Rgb565 = rgb(26, 34, 58);
const C_CELL_DARK: Rgb565 = rgb(10, 14, 28);
const C_CELL_LIGHT: Rgb565 = rgb(38, 48, 78);
const C_SHADOW: Rgb565 = rgb(5, 7, 14);
const C_TITLE: Rgb565 = rgb(250, 200, 64);
const C_TEXT: Rgb565 = rgb(232, 238, 250);
const C_DIM: Rgb565 = rgb(140, 156, 184);
const C_WHITE: Rgb565 = rgb(255, 255, 255);
const C_ACCENT_GREEN: Rgb565 = rgb(74, 214, 120);

/// Базові кольори каменів (RGB888); індекс = вид каменя 1..=6.
const GEM_BASE: [(u8, u8, u8); 7] = [
    (0, 0, 0),       // 0 — порожньо
    (232, 56, 64),   // 1 — рубін (коло)
    (64, 214, 96),   // 2 — смарагд (квадрат)
    (72, 142, 255),  // 3 — сапфір (ромб)
    (255, 208, 56),  // 4 — бурштин (трикутник)
    (198, 88, 242),  // 5 — аметист (восьмикутник з отвором)
    (64, 224, 220),  // 6 — бірюза (хрест)
];

/// 12 напрямків для часточок (косинус/синус × 16).
const DIRS: [(i32, i32); 12] = [
    (16, 0),
    (14, 8),
    (8, 14),
    (0, 16),
    (-8, 14),
    (-14, 8),
    (-16, 0),
    (-14, -8),
    (-8, -14),
    (0, -16),
    (8, -14),
    (14, -8),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    NoMoves,
}

#[inline]
fn hash2(a: u32, b: u32) -> u32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^ (x >> 13)
}

#[inline]
fn px(x: i32, y: i32, c: Rgb565) {
    if x >= BOARD_X && x < BOARD_X + BOARD_SZ && y >= BOARD_Y && y < BOARD_Y + BOARD_SZ {
        put_px(x, y, c);
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32, c: Rgb565) {
    for yy in y..(y + h) {
        for xx in x..(x + w) {
            px(xx, yy, c);
        }
    }
}

fn lerp(a: i32, b: i32, p16: i32) -> i32 {
    a + (b - a) * p16 / 16
}

/* ---------- 3D-камені ---------- */

/// Один рівень яскравості каменя: `pct` — множник базового кольору (%), `flash` — підсвітка
/// білим (0..=16), `fade` — змішування з фоном клітинки (0..=16, для «привидів»).
fn make_shade(base: (u8, u8, u8), pct: i32, flash: u8, fade: u8) -> Rgb565 {
    let mix = |c: u8, bg: u8| -> u8 {
        let mut v = (c as i32 * pct / 100).clamp(0, 255);
        v += (255 - v) * flash as i32 / 16;
        v += (bg as i32 - v) * fade as i32 / 16;
        v.clamp(0, 255) as u8
    };
    rgb(mix(base.0, 26), mix(base.1, 34), mix(base.2, 58))
}

/// Висота «фацета» каменя в точці (dx,dy) відносно центра: 0 — край, 16 — вершина.
/// `None` — точка поза силуетом. Тільки ціла арифметика (без FPU).
#[inline]
fn gem_height(kind: u8, dx: i32, dy: i32, r: i32) -> Option<i32> {
    let ax = dx.abs();
    let ay = dy.abs();
    match kind {
        1 => {
            /* коло — купол */
            let d2 = dx * dx + dy * dy;
            let r2 = r * r;
            if d2 > r2 {
                None
            } else {
                Some(16 - d2 * 16 / r2)
            }
        }
        2 => {
            /* квадрат — пірамідальний фацет */
            let m = ax.max(ay);
            if m > r {
                None
            } else {
                Some(16 - m * 16 / r)
            }
        }
        3 => {
            /* ромб */
            let s = ax + ay;
            if s > r {
                None
            } else {
                Some(16 - s * 16 / r)
            }
        }
        4 => {
            /* трикутник вістрям угору */
            let t = dy + r;
            if t < 0 || dy > r || ax * 2 > t {
                return None;
            }
            let d1 = t; // від вершини
            let d2 = t - ax * 2; // від бокових сторін
            let d3 = 2 * r - t; // від основи
            let raw = d1.min(d2).min(d3);
            Some((raw * 24 / r.max(1)).clamp(0, 16))
        }
        5 => {
            /* восьмикутник */
            let m = ax.max(ay);
            let s = ax + ay;
            if m > r || s * 2 > r * 3 {
                None
            } else {
                let b1 = m * 16 / r;
                let b2 = s * 32 / (r * 3);
                Some(16 - b1.max(b2))
            }
        }
        6 => {
            /* хрест */
            let arm = (r / 3).max(1);
            let mut best: Option<i32> = None;
            if ax <= arm && ay <= r {
                let bev = (ax * 16 / arm).max(ay * 16 / r);
                best = Some(16 - bev);
            }
            if ay <= arm && ax <= r {
                let bev = (ay * 16 / arm).max(ax * 16 / r);
                let h = 16 - bev;
                best = Some(match best {
                    Some(b) => b.max(h),
                    None => h,
                });
            }
            best
        }
        _ => None,
    }
}

/// Тінь під каменем (силует зі зсувом +2,+3, темний колір без альфи).
fn gem_shadow(cx: i32, cy: i32, kind: u8, scale: i32) {
    if kind == 0 || kind > 6 || scale <= 0 {
        return;
    }
    let r = GEM_R * scale / 16 - 1;
    if r < 2 {
        return;
    }
    let sx = cx + 2;
    let sy = cy + 3;
    for y in (sy - r)..=(sy + r) {
        for x in (sx - r)..=(sx + r) {
            if gem_height(kind, x - sx, y - sy, r).is_some() {
                px(x, y, C_SHADOW);
            }
        }
    }
}

/// Малює 3D-камінь із плавним градієнтом: яскравість обчислюється попіксельно
/// за висотою фацета й напрямком світла (зверху-ліворуч), блик — із квадратичним
/// згасанням до краю (без дискретних сходинок).
fn paint_gem(cx: i32, cy: i32, kind: u8, scale: i32, flash: u8, fade: u8) {
    if kind == 0 || kind > 6 || scale <= 0 || fade >= 16 {
        return;
    }
    let (br, bg, bb) = GEM_BASE[kind as usize];
    let r = GEM_R * scale / 16;
    if r < 1 {
        return;
    }
    let ox = -(r * 2) / 5;
    let oy = -(r * 2) / 5;
    let hr = (r / 4).max(1);
    let hr2 = hr * hr;
    let hole2 = (r * r) / 9;
    let fl = flash as i32;
    let fd = fade as i32;
    /* затінена «порожнина» кільця — один колір на весь камінь */
    let hole = make_shade(GEM_BASE[kind as usize], 42, flash, fade);
    for y in (cy - r)..=(cy + r) {
        for x in (cx - r)..=(cx + r) {
            let dx = x - cx;
            let dy = y - cy;
            let Some(h) = gem_height(kind, dx, dy, r) else {
                continue;
            };
            /* отвір у камені-кільці (вид 5) */
            if kind == 5 && dx * dx + dy * dy < hole2 {
                px(x, y, hole);
                continue;
            }
            let bias = (-(dx + dy) * 8) / r; // -16..16
            let lum = (h * 3 + bias * 2) / 2; // -16..40
            /* плавна яскравість: від ~42 % на краю до ~150 % на освітленому фацеті */
            let pct = (30 + (lum + 16) * 126 / 56).clamp(18, 160);
            /* гладкий блик: квадратичне згасання від центру плями */
            let hx = dx - ox;
            let hy = dy - oy;
            let sd2 = hx * hx + hy * hy;
            let spec = if sd2 < hr2 {
                22 - sd2 * 22 / hr2 // 0..22
            } else {
                0
            };
            let shade = |c: u8, cell_bg: i32| -> u8 {
                let mut v = c as i32 * pct / 100;
                v += (255 - v) * fl / 16;
                v += (255 - v) * spec / 24;
                v += (cell_bg - v) * fd / 16;
                v.clamp(0, 255) as u8
            };
            px(x, y, rgb(shade(br, 26), shade(bg, 34), shade(bb, 58)));
        }
    }
}

/* ---------- прості ефекти ---------- */

fn ring(cx: i32, cy: i32, r: i32, c: Rgb565) {
    if r <= 0 {
        px(cx, cy, c);
        return;
    }
    let mut x = r;
    let mut y = 0;
    let mut err = 1 - r;
    while x >= y {
        px(cx + x, cy + y, c);
        px(cx + y, cy + x, c);
        px(cx - y, cy + x, c);
        px(cx - x, cy + y, c);
        px(cx - x, cy - y, c);
        px(cx - y, cy - x, c);
        px(cx + y, cy - x, c);
        px(cx + x, cy - y, c);
        y += 1;
        if err < 0 {
            err += 2 * y + 1;
        } else {
            x -= 1;
            err += 2 * (y - x) + 1;
        }
    }
}

fn spark(x: i32, y: i32, c: Rgb565, size: i32) {
    px(x, y, c);
    if size > 1 {
        px(x + 1, y, c);
        px(x, y + 1, c);
        px(x + 1, y + 1, c);
    }
}

fn line(x0: i32, y0: i32, x1: i32, y1: i32, c: Rgb565) {
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let mut x = x0;
    let mut y = y0;
    for _ in 0..256 {
        px(x, y, c);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = err * 2;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

fn dot(cx: i32, cy: i32, r: i32, c: Rgb565) {
    if r <= 0 {
        px(cx, cy, c);
        return;
    }
    for yy in -r..=r {
        for xx in -r..=r {
            if xx * xx + yy * yy <= r * r {
                px(cx + xx, cy + yy, c);
            }
        }
    }
}

fn star(cx: i32, cy: i32, arm: i32, c: Rgb565) {
    for d in -arm..=arm {
        px(cx + d, cy, c);
        px(cx, cy + d, c);
        if d.abs() <= arm / 2 {
            px(cx + d, cy + d, c);
            px(cx - d, cy + d, c);
        }
    }
}

/* ---------- геометрія поля ---------- */

fn cell_pos(i: usize) -> (i32, i32) {
    let c = (i % GAME_N) as i32;
    let r = (i / GAME_N) as i32;
    (
        BOARD_X + GAP + c * (CELL + GAP),
        BOARD_Y + GAP + r * (CELL + GAP),
    )
}

fn cell_center_rc(r: i32, c: i32) -> (i32, i32) {
    (
        BOARD_X + GAP + c * (CELL + GAP) + CELL / 2,
        BOARD_Y + GAP + r * (CELL + GAP) + CELL / 2,
    )
}

fn cell_center(i: usize) -> (i32, i32) {
    cell_center_rc((i / GAME_N) as i32, (i % GAME_N) as i32)
}

fn draw_board_bg() {
    fill(BOARD_X, BOARD_Y, BOARD_SZ as u32, BOARD_SZ as u32, C_BOARD);
    for i in 0..GAME_CELLS {
        let (x, y) = cell_pos(i);
        fill(x, y, CELL as u32, CELL as u32, C_CELL);
        /* вдавлена 3D-клітинка: тінь зверху/ліворуч, блиск знизу/праворуч */
        rect(x, y, CELL, 1, C_CELL_DARK);
        rect(x, y, 1, CELL, C_CELL_DARK);
        rect(x, y + CELL - 1, CELL, 1, C_CELL_LIGHT);
        rect(x + CELL - 1, y, 1, CELL, C_CELL_LIGHT);
    }
}

/// Кутові дужки навколо клітинки — підсвітка можливого місця ходу.
fn bracket(x: i32, y: i32, size: i32, c: Rgb565) {
    let a = 7;
    rect(x, y, a, 2, c);
    rect(x, y, 2, a, c);
    rect(x + size - a, y, a, 2, c);
    rect(x + size - 2, y, 2, a, c);
    rect(x, y + size - 2, a, 2, c);
    rect(x, y + size - a, 2, a, c);
    rect(x + size - a, y + size - 2, a, 2, c);
    rect(x + size - 2, y + size - a, 2, a, c);
}

/// Сусідні клітинки, обмін із якими дасть лінію 3+ (тобто куди справді варто ходити).
fn valid_targets(b: &GemBoard, cell: usize) -> [bool; GAME_CELLS] {
    let mut m = [false; GAME_CELLS];
    let r = (cell / GAME_N) as i32;
    let c = (cell % GAME_N) as i32;
    for (dr, dc) in [(0i32, 1i32), (0, -1), (1, 0), (-1, 0)] {
        let nr = r + dr;
        let nc = c + dc;
        if nr < 0 || nc < 0 || nr >= GAME_N as i32 || nc >= GAME_N as i32 {
            continue;
        }
        let j = (nr as usize) * GAME_N + nc as usize;
        let mut t = *b;
        t.swap_cells(cell, j);
        if t.has_match() {
            m[j] = true;
        }
    }
    m
}

fn draw_board(b: &GemBoard) {
    draw_board_bg();
    /* спершу всі тіні, потім усі камені — щоб тінь не лягала поверх сусіднього каменя */
    for i in 0..GAME_CELLS {
        if b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            gem_shadow(cx, cy, b.cell[i], 16);
        }
    }
    for i in 0..GAME_CELLS {
        if b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            paint_gem(cx, cy, b.cell[i], 16, 0, 0);
        }
    }
}

/// Кадр переміщення. `fx` обирає один із 6 ефектів:
/// 0 — шлейф-привиди, 1 — іскри, 2 — пульс + кільця,
/// 3 — електрична дуга, 4 — орбітальні іскри, 5 — лінії швидкості.
fn draw_swap_frame(b: &GemBoard, a: usize, bb: usize, f: i32, fx: u32) {
    draw_board_bg();
    for i in 0..GAME_CELLS {
        if i == a || i == bb || b.cell[i] == 0 {
            continue;
        }
        let (cx, cy) = cell_center(i);
        gem_shadow(cx, cy, b.cell[i], 16);
    }
    let (ax, ay) = cell_center(a);
    let (bx, by) = cell_center(bb);
    let p16 = f * 16 / SWAP_FRAMES;
    let mid = f == (SWAP_FRAMES + 1) / 2;
    let variant = fx % 6;
    let scale = if (variant == 2 || variant == 5) && mid { 12 } else { 16 };
    let gx = lerp(ax, bx, p16);
    let gy = lerp(ay, by, p16);
    let hx = lerp(bx, ax, p16);
    let hy = lerp(by, ay, p16);
    gem_shadow(gx, gy, b.cell[a], scale);
    gem_shadow(hx, hy, b.cell[bb], scale);

    for i in 0..GAME_CELLS {
        if i == a || i == bb || b.cell[i] == 0 {
            continue;
        }
        let (cx, cy) = cell_center(i);
        paint_gem(cx, cy, b.cell[i], 16, 0, 0);
    }

    let ka = b.cell[a];
    let kb = b.cell[bb];
    match variant {
        0 => {
            for k in 0..2u32 {
                let lag = (k as i32 + 1) * 4;
                let pg = p16 - lag;
                if pg > 0 {
                    let fade = 9 + k as u8 * 4;
                    paint_gem(lerp(ax, bx, pg), lerp(ay, by, pg), ka, 16, 0, fade);
                    paint_gem(lerp(bx, ax, pg), lerp(by, ay, pg), kb, 16, 0, fade);
                }
            }
        }
        1 => {
            for k in 0..5u32 {
                let ph = hash2((a as u32) * 31 + k, bb as u32);
                let lag = 2 + k as i32 * 2;
                let pg = p16 - lag;
                if pg > 0 {
                    let jx = ((ph >> 4) % 7) as i32 - 3;
                    let jy = ((ph >> 10) % 7) as i32 - 3;
                    let size = 1 + (k as i32 % 2);
                    let sp = make_shade(GEM_BASE[ka as usize], 190, 6, 0);
                    spark(
                        lerp(ax, bx, pg) + jx,
                        lerp(ay, by, pg) + jy,
                        sp,
                        size,
                    );
                    let sp2 = make_shade(GEM_BASE[kb as usize], 190, 6, 0);
                    spark(
                        lerp(bx, ax, pg) - jx,
                        lerp(by, ay, pg) - jy,
                        sp2,
                        size,
                    );
                }
            }
        }
        2 => {
            let rad = 4 + f * 2;
            let ca = make_shade(GEM_BASE[ka as usize], 170, 8, 0);
            let cb = make_shade(GEM_BASE[kb as usize], 170, 8, 0);
            ring(ax, ay, rad, ca);
            ring(bx, by, rad, cb);
        }
        3 => {
            /* електрична дуга між двома каменями (зигзаг, що дрижить) */
            let c_main = make_shade(
                (160, 220, 255),
                150 + f * 10,
                8,
                0,
            );
            let c_hot = C_WHITE;
            let mut pts = [(0i32, 0i32); 5];
            pts[0] = (ax, ay);
            pts[4] = (bx, by);
            for s in 1..4usize {
                let t = s as i32 * 4;
                let h = hash2(fx.wrapping_mul(131) + s as u32 * 7, f as u32);
                let jit = (h % 13) as i32 - 6;
                let nx = lerp(ax, bx, t);
                let ny = lerp(ay, by, t);
                /* зсув перпендикулярно напрямку дуги */
                if (bx - ax).abs() >= (by - ay).abs() {
                    pts[s] = (nx, ny + jit);
                } else {
                    pts[s] = (nx + jit, ny);
                }
            }
            for s in 0..4 {
                let c = if s % 2 == 0 { c_main } else { c_hot };
                line(pts[s].0, pts[s].1, pts[s + 1].0, pts[s + 1].1, c);
                line(pts[s].0, pts[s].1 + 1, pts[s + 1].0, pts[s + 1].1 + 1, c_main);
            }
            if mid {
                star(ax, ay, 4, c_hot);
                star(bx, by, 4, c_hot);
            }
        }
        4 => {
            /* орбітальні іскри навколо середини обміну */
            let mx = (ax + bx) / 2;
            let my = (ay + by) / 2;
            let off = (f * 2) as usize;
            for k in 0..8u32 {
                let h = hash2(k, fx);
                let d = DIRS[((k as usize) * 3 + off) % 12];
                let rad = 10 + (h % 5) as i32 + (f % 2) * 2;
                let c = if k % 2 == 0 {
                    make_shade(GEM_BASE[ka as usize], 190, 6, 0)
                } else {
                    make_shade(GEM_BASE[kb as usize], 190, 6, 0)
                };
                let sx = mx + d.0 * rad / 16;
                let sy = my + d.1 * rad / 16;
                spark(sx, sy, c, if k % 3 == 0 { 2 } else { 1 });
                /* хвіст орбіти— тьмяніша точка позаду */
                let d2 = DIRS[((k as usize) * 3 + off + 11) % 12];
                let ct = if k % 2 == 0 {
                    make_shade(GEM_BASE[ka as usize], 150, 0, 10)
                } else {
                    make_shade(GEM_BASE[kb as usize], 150, 0, 10)
                };
                px(mx + d2.0 * rad / 16, my + d2.1 * rad / 16, ct);
            }
        }
        _ => {
            /* лінії швидкості вздовж траєкторій */
            let ca = make_shade(GEM_BASE[ka as usize], 175, 8, 3);
            let cb_ = make_shade(GEM_BASE[kb as usize], 175, 8, 3);
            for k in 0..4 {
                let back = p16 - 2 - k * 2;
                if back > 0 {
                    line(
                        lerp(ax, bx, back),
                        lerp(ay, by, back),
                        lerp(ax, bx, p16),
                        lerp(ay, by, p16),
                        ca,
                    );
                    line(
                        lerp(bx, ax, back),
                        lerp(by, ay, back),
                        lerp(bx, ax, p16),
                        lerp(by, ay, p16),
                        cb_,
                    );
                }
            }
            /* короткі штрихи навколо каменів (вібрація) */
            if mid {
                for k in 0..6u32 {
                    let d = DIRS[((k as usize) * 2 + (f as usize)) % 12];
                    let c = if k % 2 == 0 { ca } else { cb_ };
                    line(
                        gx + d.0 * 6 / 16,
                        gy + d.1 * 6 / 16,
                        gx + d.0 * 12 / 16,
                        gy + d.1 * 12 / 16,
                        c,
                    );
                    line(
                        hx - d.0 * 6 / 16,
                        hy - d.1 * 6 / 16,
                        hx - d.0 * 12 / 16,
                        hy - d.1 * 12 / 16,
                        c,
                    );
                }
            }
        }
    }

    let flash = if variant == 2 && mid { 6 } else { 0 };
    paint_gem(gx, gy, ka, scale, flash, 0);
    paint_gem(hx, hy, kb, scale, flash, 0);
    if variant == 2 && mid {
        let c1 = make_shade(GEM_BASE[ka as usize], 200, 10, 0);
        star(ax, ay, 4, c1);
        let c2 = make_shade(GEM_BASE[kb as usize], 200, 10, 0);
        star(bx, by, 4, c2);
    }
}

fn draw_fall_frame(b: &GemBoard, fall: &Fall, f: i32) {
    draw_board_bg();
    let mut busy = [false; GAME_CELLS];
    for m in fall.iter() {
        busy[(m.to_r as usize) * GAME_N + (m.to_c as usize)] = true;
    }
    let p16 = f * 16 / FALL_FRAMES;
    /* тіні нерухомих каменів */
    for (i, &is_busy) in busy.iter().enumerate() {
        if !is_busy && b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            gem_shadow(cx, cy, b.cell[i], 16);
        }
    }
    /* тіні рухомих */
    for m in fall.iter() {
        let (fx, fy) = cell_center_rc(m.from_r as i32, m.from_c as i32);
        let (tx, ty) = cell_center_rc(m.to_r as i32, m.to_c as i32);
        gem_shadow(
            lerp(fx, tx, p16),
            lerp(fy, ty, p16),
            m.value,
            16,
        );
    }
    for (i, &is_busy) in busy.iter().enumerate() {
        if !is_busy && b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            paint_gem(cx, cy, b.cell[i], 16, 0, 0);
        }
    }
    for m in fall.iter() {
        let (fx, fy) = cell_center_rc(m.from_r as i32, m.from_c as i32);
        let (tx, ty) = cell_center_rc(m.to_r as i32, m.to_c as i32);
        /* легкий шлейф позаду рухомого каменя */
        let pg = p16 - 5;
        if pg > 0 {
            paint_gem(
                lerp(fx, tx, pg),
                lerp(fy, ty, pg),
                m.value,
                16,
                0,
                13,
            );
        }
        paint_gem(
            lerp(fx, tx, p16),
            lerp(fy, ty, p16),
            m.value,
            16,
            0,
            0,
        );
    }
}

/// Кадр знищення каменів. `fx` обирає один із 8 ефектів:
/// 0 — розліт іскр, 1 — ударна хвиля, 2 — осколки, 3 — спалах+зірка,
/// 4 — імплозія, 5 — блискавки, 6 — бульбашки, 7 — розсипання на пікселі.
fn draw_clear_frame(
    b: &GemBoard,
    mask: &[bool; GAME_CELLS],
    kinds: &[u8; GAME_CELLS],
    f: i32,
    fx: u32,
) {
    draw_board_bg();
    for i in 0..GAME_CELLS {
        if b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            gem_shadow(cx, cy, b.cell[i], 16);
        }
    }
    for i in 0..GAME_CELLS {
        if b.cell[i] != 0 {
            let (cx, cy) = cell_center(i);
            paint_gem(cx, cy, b.cell[i], 16, 0, 0);
        }
    }

    let variant = fx % 8;
    let t = f;
    for i in 0..GAME_CELLS {
        if !mask[i] || kinds[i] == 0 {
            continue;
        }
        let kind = kinds[i];
        let base = GEM_BASE[kind as usize];
        let (cx, cy) = cell_center(i);
        let bright = make_shade(base, 180, 4, 0);
        let hot = make_shade(base, 150, 12, 0);
        match variant {
            0 => {
                /* розліт іскр + камінь стискається */
                if t <= 4 {
                    let scale = (16 - t * 2).max(2);
                    paint_gem(cx, cy, kind, scale, 0, 0);
                }
                if t < 5 {
                    for k in 0..7u32 {
                        let h = hash2(i as u32 * 131 + 7, k * 17 + fx);
                        let dir = DIRS[(h % 12) as usize];
                        let speed = 1 + ((h >> 8) % 3) as i32;
                        let dist = t * speed * 3;
                        let sx = cx + dir.0 * dist / 16;
                        let sy = cy + dir.1 * dist / 16 + t * t / 6;
                        let c = if (h >> 16) & 1 == 0 { bright } else { hot };
                        let size = if t < 3 { 2 } else { 1 };
                        spark(sx, sy, c, size);
                    }
                }
            }
            1 => {
                /* ударна хвиля: кільця + білий спалах */
                if t == 0 {
                    blend_fill(cx - 8, cy - 8, 16, 16, C_WHITE, 180);
                }
                if t <= 5 {
                    let rad = 2 + t * 3;
                    let rc = if t < 3 { hot } else { bright };
                    ring(cx, cy, rad, rc);
                    if t < 4 {
                        ring(cx, cy, (rad - 1).max(0), bright);
                    }
                }
                let scale = (16 - t * 3).max(0);
                if scale > 0 {
                    paint_gem(cx, cy, kind, scale, (16 - t * 3).max(0) as u8, 0);
                }
            }
            2 => {
                /* осколки: 4 квадранти розлітаються */
                if t == 0 {
                    paint_gem(cx, cy, kind, 16, 10, 0);
                } else if t <= 5 {
                    let sz = (5 - t / 2).max(2);
                    let d = t * 2;
                    let grav = t * t / 4;
                    let dark = make_shade(base, 70, 0, 0);
                    let mid = make_shade(base, 110, 0, 0);
                    let dirs: [(i32, i32); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];
                    for (q, &(sx, sy)) in dirs.iter().enumerate() {
                        let j = (hash2(i as u32 + 3, q as u32) % 4) as i32;
                        let offx = sx * (d + j);
                        let offy = sy * (d - j / 2) + grav;
                        let c = match q {
                            0 => bright,
                            1 => hot,
                            2 => dark,
                            _ => mid,
                        };
                        fill(cx + offx - sz / 2, cy + offy - sz / 2, sz as u32, sz as u32, c);
                    }
                }
            }
            3 => {
                /* білий спалах + зірка, що розростається */
                if t <= 3 {
                    let flash = (16 - t * 4).max(0) as u8;
                    paint_gem(cx, cy, kind, 16 + t * 2, flash, 0);
                }
                if (1..=5).contains(&t) {
                    let arm = 3 + t * 2;
                    let c = if t < 3 { C_WHITE } else { bright };
                    for d in -arm..=arm {
                        let c2 = if d.abs() < arm / 2 { c } else { hot };
                        px(cx + d, cy, c2);
                        px(cx, cy + d, c2);
                        if d.abs() <= arm / 2 {
                            px(cx + d, cy + d, hot);
                            px(cx - d, cy + d, hot);
                        }
                    }
                }
            }
            4 => {
                /* імплозія: кільце стискається, іскри злітаються до центру */
                if t <= 2 {
                    let scale = (16 + t * 2).min(20);
                    paint_gem(cx, cy, kind, scale, (t * 6) as u8, 0);
                }
                let rr = (16 - t * 3).max(0);
                if rr > 0 {
                    ring(cx, cy, rr, if t < 3 { hot } else { bright });
                    if t < 3 {
                        ring(cx, cy, (rr - 2).max(0), bright);
                    }
                }
                if t < 5 {
                    for k in 0..8u32 {
                        let h = hash2(i as u32 * 97 + 5, k * 29 + fx);
                        let dir = DIRS[(h % 12) as usize];
                        let sx = cx + dir.0 * rr / 16;
                        let sy = cy + dir.1 * rr / 16;
                        let c = if (h >> 12) & 1 == 0 { bright } else { hot };
                        spark(sx, sy, c, if t < 3 { 2 } else { 1 });
                    }
                }
                if t >= 5 {
                    star(cx, cy, 3, C_WHITE);
                }
            }
            5 => {
                /* блискавки-розряди від центру каменя */
                if t <= 2 {
                    paint_gem(cx, cy, kind, 16, (t * 6) as u8, 0);
                }
                if (1..=5).contains(&t) {
                    let c = if t < 3 { C_WHITE } else { bright };
                    for k in 0..4u32 {
                        let h = hash2(i as u32 * 53 + 11, k * 13 + fx);
                        let dir = DIRS[(h % 12) as usize];
                        let len = 4 + t * 2 + ((h >> 8) % 4) as i32;
                        let mut lx = cx;
                        let mut ly = cy;
                        for s in 1..=3u32 {
                            let seg = s as i32 * len / 3;
                            let jx = ((hash2(h.wrapping_add(s), 7) % 5) as i32) - 2;
                            let jy = ((hash2(h.wrapping_add(s), 19) % 5) as i32) - 2;
                            let nx = cx + dir.0 * seg / 16 + jx;
                            let ny = cy + dir.1 * seg / 16 + jy;
                            line(lx, ly, nx, ny, c);
                            if t < 4 {
                                line(lx + 1, ly, nx + 1, ny, hot);
                            }
                            lx = nx;
                            ly = ny;
                        }
                    }
                }
            }
            6 => {
                /* бульбашки, що спливають угору */
                if t <= 3 {
                    let scale = (16 - t * 4).max(4);
                    paint_gem(cx, cy, kind, scale, 0, (t * 3) as u8);
                }
                if (1..=5).contains(&t) {
                    for k in 0..6u32 {
                        let h = hash2(i as u32 * 71 + 3, k * 23 + fx);
                        let bx = cx + ((h % 17) as i32) - 8;
                        let wob = (((h >> 6) % 3) as i32 - 1) * (t / 2);
                        let by = cy + 4 - t * 2 - ((h >> 10) % 4) as i32;
                        let c = if (h >> 14) & 1 == 0 { bright } else { hot };
                        dot(bx + wob, by, if k % 2 == 0 { 2 } else { 1 }, c);
                    }
                }
            }
            7 => {
                /* розсипання на пікселі */
                let mid_c = make_shade(base, 110, 0, 0);
                let lo_c = make_shade(base, 55, 0, 0);
                let r = GEM_R;
                for gy in (-r..=r).step_by(3) {
                    for gx in (-r..=r).step_by(3) {
                        if gem_height(kind, gx, gy, r).is_none() {
                            continue;
                        }
                        let h = hash2(
                            (i as u32) * 131 + ((gx + 16) as u32) * 7,
                            (gy + 16) as u32,
                        );
                        let dx = ((h % 7) as i32) - 3;
                        let dy = (((h >> 4) % 7) as i32) - 3;
                        let sx = cx + gx + dx * t;
                        let sy = cy + gy + dy * t + t * t / 4;
                        let c = match (h >> 9) % 3 {
                            0 => bright,
                            1 => mid_c,
                            _ => lo_c,
                        };
                        spark(sx, sy, c, if t < 3 { 2 } else { 1 });
                    }
                }
            }
            _ => {}
        }
    }
}

/// Підсвічує вибраний камінь (пульсуюча золота рамка + світіння) і клітинки,
/// куди його можна перемістити з утворенням лінії (зелені дужки + світіння).
fn draw_selection(sel: Option<u8>, b: &GemBoard, phase: u32) {
    let Some(i) = sel else { return };
    let cell = i as usize;
    let (x, y) = cell_pos(cell);
    /* 0..3 — «дихання» яскравості */
    let pulse = match phase % 4 {
        0 => 0,
        1 => 2,
        2 => 3,
        _ => 1,
    };
    /* вибраний камінь: золоте світіння + подвійна рамка */
    blend_fill(
        x,
        y,
        CELL as u32,
        CELL as u32,
        C_TITLE,
        30 + pulse as u8 * 18,
    );
    let border = if phase % 2 == 0 { C_WHITE } else { C_TITLE };
    stroke_rect(
        x - 1,
        y - 1,
        (CELL + 2) as u32,
        (CELL + 2) as u32,
        border,
    );
    stroke_rect(x, y, CELL as u32, CELL as u32, C_TITLE);
    bracket(x, y, CELL, C_TITLE);

    /* можливі цілі обміну */
    let targets = valid_targets(b, cell);
    for j in 0..GAME_CELLS {
        if !targets[j] {
            continue;
        }
        let (tx, ty) = cell_pos(j);
        blend_fill(
            tx,
            ty,
            CELL as u32,
            CELL as u32,
            C_ACCENT_GREEN,
            26 + pulse as u8 * 16,
        );
        bracket(tx, ty, CELL, C_ACCENT_GREEN);
        /* шеврон-стрілка з боку вибраного каменя в напрямку цілі */
        let cx = tx + CELL / 2;
        let cy = ty + CELL / 2;
        let (dx, dy) = (tx - x, ty - y);
        let arrow = if phase % 2 == 0 {
            C_WHITE
        } else {
            C_ACCENT_GREEN
        };
        if dx > 0 {
            line(cx - 4, cy - 4, cx + 1, cy, arrow);
            line(cx - 4, cy + 4, cx + 1, cy, arrow);
        } else if dx < 0 {
            line(cx + 4, cy - 4, cx - 1, cy, arrow);
            line(cx + 4, cy + 4, cx - 1, cy, arrow);
        } else if dy > 0 {
            line(cx - 4, cy - 4, cx, cy + 1, arrow);
            line(cx + 4, cy - 4, cx, cy + 1, arrow);
        } else {
            line(cx - 4, cy + 4, cx, cy - 1, arrow);
            line(cx + 4, cy + 4, cx, cy - 1, arrow);
        }
    }
}

fn draw_panel(score: u32, best: u32, combo: u32, demo_mode: bool) {
    fill(PANEL_X, 0, PANEL_W as u32, SCREEN_H as u32, C_BG);

    text(PANEL_X + 4, 4, "JEWELS", FontKind::Bold, C_TITLE);

    text(PANEL_X + 4, 28, "SCORE", FontKind::Small, C_DIM);
    let mut b1 = [0u8; 10];
    text(
        PANEL_X + 4,
        40,
        u32_str(score, &mut b1),
        FontKind::Bold,
        C_TEXT,
    );

    text(PANEL_X + 4, 64, "BEST", FontKind::Small, C_DIM);
    let mut b2 = [0u8; 10];
    text(
        PANEL_X + 4,
        76,
        u32_str(best, &mut b2),
        FontKind::Bold,
        C_TITLE,
    );

    if combo > 1 {
        let mut lb = LineBuf::<12>::new();
        let _ = write!(lb, "x{}", combo);
        text(PANEL_X + 4, 102, "COMBO", FontKind::Small, C_DIM);
        text(PANEL_X + 4, 114, lb.as_str(), FontKind::Large, C_TITLE);
    } else if demo_mode {
        text(PANEL_X + 4, 110, "AUTO BOT", FontKind::Small, C_ACCENT_GREEN);
    }

    draw_btn(
        BTN_NEW,
        "NEW",
        FontKind::Bold,
        BTN_STD_BG,
        C_TEXT,
        BTN_STD_BORDER,
    );
    draw_demo_btn(BTN_DEMO, demo_mode, FontKind::Small);
    draw_exit_btn(BTN_EXIT, FontKind::Bold);
}

fn draw_overlay(score: u32, best: u32) {
    let w = 212u32;
    let h = 112u32;
    let x = BOARD_X + (BOARD_SZ - w as i32) / 2;
    let y = (SCREEN_H - h as i32) / 2;
    fill(x, y, w, h, C_BOARD);
    stroke_rect(x, y, w, h, C_TITLE);
    text_centered(
        x + (w as i32) / 2,
        y + 16,
        "NO MOVES",
        FontKind::Large,
        C_TITLE,
    );
    let mut lb = LineBuf::<32>::new();
    let _ = write!(lb, "SCORE {}  BEST {}", score, best);
    text_centered(
        x + (w as i32) / 2,
        y + 50,
        lb.as_str(),
        FontKind::Small,
        C_TEXT,
    );
    text_centered(
        x + (w as i32) / 2,
        y + 84,
        "TAP BOARD TO CONTINUE",
        FontKind::Small,
        C_DIM,
    );
}

fn draw_all(b: &GemBoard, sel: Option<u8>, score: u32, best: u32, demo_mode: bool, ov: Overlay) {
    fill(0, 0, SCREEN_W as u32, SCREEN_H as u32, C_BG);
    draw_board(b);
    draw_selection(sel, b, 0);
    draw_panel(score, best, 1, demo_mode);
    if matches!(ov, Overlay::NoMoves) {
        draw_overlay(score, best);
    }
}

fn paint_board(hw: &mut HwBoard) {
    hw.present_rect(
        BOARD_X as u16,
        BOARD_Y as u16,
        BOARD_SZ as u16,
        BOARD_SZ as u16,
    );
}

fn paint_panel(hw: &mut HwBoard) {
    hw.present_rect(PANEL_X as u16, 0, PANEL_W as u16, SCREEN_H as u16);
}

fn hit_cell(p: Point) -> Option<usize> {
    if !in_box(p, BOARD_X, BOARD_Y, BOARD_SZ, BOARD_SZ) {
        return None;
    }
    for i in 0..GAME_CELLS {
        let (x, y) = cell_pos(i);
        if in_box(p, x, y, CELL, CELL) {
            return Some(i);
        }
    }
    None
}

fn do_swap(
    hw: &mut HwBoard,
    board: &mut GemBoard,
    a: usize,
    b: usize,
    score: &mut u32,
    best: &mut u32,
    demo_mode: bool,
) {
    let swap_fx = board.random_u32();
    board.swap_cells(a, b);
    for f in 1..=SWAP_FRAMES {
        draw_swap_frame(board, a, b, f, swap_fx);
        paint_board(hw);
        hw.delay.delay_millis(SWAP_MS);
    }
    if !board.has_match() {
        board.swap_cells(a, b);
        for f in 1..=SWAP_FRAMES {
            draw_swap_frame(board, a, b, f, swap_fx);
            paint_board(hw);
            hw.delay.delay_millis(SWAP_MS);
        }
        draw_board(board);
        paint_board(hw);
        return;
    }

    let mut combo = 1u32;
    let mut best_raised = false;
    loop {
        let mask = board.find_matches();
        if !mask.iter().any(|&x| x) {
            break;
        }
        /* види каменів до очищення — щоб намалювати анімацію знищення */
        let mut kinds = [0u8; GAME_CELLS];
        for i in 0..GAME_CELLS {
            if mask[i] {
                kinds[i] = board.cell[i];
            }
        }
        let cleared = board.clear_matches(&mask);
        *score += GemBoard::points(cleared, combo);
        if *score > *best {
            *best = *score;
            best_raised = true;
        }

        let clear_fx = board.random_u32();
        for f in 0..=CLEAR_FRAMES {
            draw_clear_frame(board, &mask, &kinds, f, clear_fx);
            paint_board(hw);
            hw.delay.delay_millis(CLEAR_MS);
        }
        draw_board(board);
        paint_board(hw);

        let fall = board.collapse();
        for f in 1..=FALL_FRAMES {
            draw_fall_frame(board, &fall, f);
            paint_board(hw);
            hw.delay.delay_millis(FALL_MS);
        }
        draw_board(board);
        paint_board(hw);

        draw_panel(*score, *best, combo + 1, demo_mode);
        paint_panel(hw);
        combo += 1;
    }

    if best_raised {
        hw.save_best(SAVE_FILE, *best);
    }

    draw_board(board);
    paint_board(hw);
    draw_panel(*score, *best, 1, demo_mode);
    paint_panel(hw);
}

#[esp_hal::main]
fn main() -> ! {
    let mut hw = HwBoard::init();
    let (run, failed) = selftest_checks();
    println!("JEWELS: selftest {}/{} failed={}", run - failed, run, failed);

    let mut demo_mode = hw.start_in_demo(cfg!(feature = "demo"));
    let mut best = hw.load_best(SAVE_FILE);
    let mut board = GemBoard::new(hw.rng.random());
    let mut score = 0u32;
    let mut sel: Option<u8> = None;
    let mut overlay = Overlay::None;

    draw_all(&board, sel, score, best, demo_mode, overlay);
    let t0 = Instant::now();
    hw.present_all();
    println!(
        "JEWELS: старт, кадр = {} ms, demo={}",
        elapsed_ms(t0),
        demo_mode
    );

    if cfg!(feature = "framedump") {
        dump_frame_hex();
    }

    let mut sel_phase = 0u32;
    let mut sel_ticks = 0u32;

    let mut demo_ticks = 0u32;
    let mut was_pressed = false;
    let mut press = Point::zero();
    let mut press_cell: Option<usize> = None;
    let mut touch_consumed = false;
    let mut swipe_hold = 0u32;

    #[derive(Clone, Copy)]
    enum Action {
        None,
        Swap(usize, usize),
        NewGame,
        ToggleDemo,
        CloseNoMoves,
        Exit,
    }

    loop {
        let mut uart_act = Action::None;
        if let Some(ch) = hw.poll_uart_byte() {
            match ch {
                b'X' | b'x' | b'Q' | b'q' => uart_act = Action::Exit,
                b'D' | b'd' => uart_act = Action::ToggleDemo,
                _ => {}
            }
        }
        let pressed = hw.touch.pressed();
        let mut sel_changed = false;
        let mut action = uart_act;

        if pressed {
            let p = hw.touch.point();
            if !was_pressed {
                /* ---- початок дотику (DOWN): діємо одразу, без чекання відпускання ----
                 * (резистивний екран при відпусканні дає стрибок координат ~25-30 px) */
                press = p;
                touch_consumed = false;
                swipe_hold = 0;
                press_cell = None;
                if matches!(overlay, Overlay::NoMoves) {
                    action = Action::CloseNoMoves;
                    touch_consumed = true;
                } else if BTN_EXIT.contains(p) {
                    action = Action::Exit;
                    touch_consumed = true;
                } else if BTN_DEMO.contains(p) {
                    action = Action::ToggleDemo;
                    touch_consumed = true;
                } else if BTN_NEW.contains(p) {
                    action = Action::NewGame;
                    touch_consumed = true;
                } else if let Some(cell) = hit_cell(p) {
                    press_cell = Some(cell);
                    match sel {
                        Some(s) if s as usize == cell => {
                            /* повторний тап по виділеному — зняти виділення */
                            sel = None;
                            sel_changed = true;
                            draw_board(&board);
                            draw_selection(sel, &board, 0);
                            paint_board(&mut hw);
                        }
                        Some(s) if GemBoard::adjacent(s as usize, cell) => {
                            /* тап по сусіду виділеного — обмін */
                            sel = None;
                            sel_changed = true;
                            action = Action::Swap(s as usize, cell);
                            touch_consumed = true;
                        }
                        _ => {
                            /* виділити камінь */
                            sel = Some(cell as u8);
                            sel_changed = true;
                            draw_board(&board);
                            draw_selection(sel, &board, 0);
                            paint_board(&mut hw);
                        }
                    }
                }
            } else if !touch_consumed {
                /* ---- палець на екрані: свайп зараховуємо лише за стійкого руху ----
                 * (3 відліки поспіль >= 18 px — короткий «хвіст» при відпусканні не спрацює) */
                if let Some(cell) = press_cell {
                    let dx = p.x - press.x;
                    let dy = p.y - press.y;
                    let adx = dx.abs();
                    let ady = dy.abs();
                    if adx >= 18 || ady >= 18 {
                        swipe_hold += 1;
                        if swipe_hold >= 3 {
                            touch_consumed = true;
                            let r = (cell / GAME_N) as i32;
                            let c = (cell % GAME_N) as i32;
                            let (nr, nc) = if adx >= ady {
                                (r, c + if dx > 0 { 1 } else { -1 })
                            } else {
                                (r + if dy > 0 { 1 } else { -1 }, c)
                            };
                            if (0..GAME_N as i32).contains(&nr)
                                && (0..GAME_N as i32).contains(&nc)
                            {
                                sel = None;
                                sel_changed = true;
                                action = Action::Swap(cell, (nr as usize) * GAME_N + (nc as usize));
                            }
                        }
                    } else {
                        swipe_hold = 0;
                    }
                }
            }
        }

        if demo_mode && matches!(action, Action::None) && !pressed {
            demo_ticks = demo_ticks.wrapping_add(1);
            if demo_ticks.is_multiple_of(38) {
                action = match overlay {
                    Overlay::NoMoves => Action::CloseNoMoves,
                    Overlay::None => match board.find_valid_move() {
                        Some((a, b)) => Action::Swap(a, b),
                        None => Action::NewGame,
                    },
                };
            }
        }

        match action {
            Action::None => {}
            Action::Exit => {
                hw.save_best(SAVE_FILE, best);
                println!("JEWELS: вихід у GameLauncher (best={})", best);
                hw.exit_to_launcher();
            }
            Action::ToggleDemo => {
                demo_mode = !demo_mode;
                demo_ticks = 0;
                draw_panel(score, best, 1, demo_mode);
                paint_panel(&mut hw);
            }
            Action::CloseNoMoves => {
                overlay = Overlay::None;
                draw_all(&board, sel, score, best, demo_mode, overlay);
                hw.present_all();
            }
            Action::NewGame => {
                board = GemBoard::new(hw.rng.random());
                score = 0;
                sel = None;
                overlay = Overlay::None;
                draw_all(&board, sel, score, best, demo_mode, overlay);
                hw.present_all();
            }
            Action::Swap(a, b) => {
                sel = None;
                sel_changed = true;
                do_swap(&mut hw, &mut board, a, b, &mut score, &mut best, demo_mode);
                if !board.has_move() {
                    board.shuffle();
                    overlay = Overlay::NoMoves;
                    draw_all(&board, sel, score, best, demo_mode, overlay);
                    hw.present_all();
                }
            }
        }

        /* Пульсація підсвітки вибраного каменя й можливих цілей (поки нічого не робимо). */
        if sel_changed {
            sel_phase = 0;
            sel_ticks = 0;
        } else if matches!(action, Action::None) && sel.is_some() && !pressed {
            sel_ticks = sel_ticks.wrapping_add(1);
            if sel_ticks >= 2 {
                sel_ticks = 0;
                sel_phase = (sel_phase + 1) % 4;
                draw_board(&board);
                draw_selection(sel, &board, sel_phase);
                paint_board(&mut hw);
            }
        }

        was_pressed = pressed;
        hw.delay.delay_millis(10);
    }
}
