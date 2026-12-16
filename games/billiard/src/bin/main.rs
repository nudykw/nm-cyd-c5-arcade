//! `BILLIARD` — більярд із псевдо-3D для NM-CYD-C5 (ESP32-C5).
//!
//! Кулі — сфери з шейдингом (спрайти генеруються на старті), тіні, деревʼяні борти з
//! фаскою, сукно з градієнтом, кій-конус із тінню й підйомом. Фізика й правила — у
//! `games/billiard/src/game.rs` (перевіряються на хості).
//!
//! Керування (один палець):
//! - тап по кулі — якір (ретикул у точці дотику), тягнеш від нього — кій і сила удару,
//!   відпускаєш — удар; сила нормована на край екрана (повна сила досяжна біля краю);
//! - меню під час гри сховане: язичок 6×56 px на правому краю, свайп від краю вліво
//!   витягує шухляду (режим, суперник, перемикачі, нова партія, DEMO, EXIT);
//! - `TAP-TAP` (перемикач у шухляді): перший тап — якір, другий — точка відпускання.
//!
//! UART 115200: `X`/`Q` — вихід, `D` — демо, `S` — статус, `R` — нова партія,
//! `M` — наступний режим, `O` — наступний суперник, `A` — удар ШІ, `B` — розбити,
//! `T<x><y>` — поставити біток (% сукна, напр. `T2050`), `P` — друк сили/напрямку,
//! `1`..`5` — вибір режиму, `?` — знімок екрана.

#![no_std]
#![no_main]

use core::fmt::Write;
use cyd_c5_common::{
    Board, SCREEN_H, SCREEN_W, fb_mut,
    ui::{
        ACCENT_CYAN, ACCENT_GOLD, ACCENT_GREEN, ACCENT_RED, BG_DEEP, BTN_STD_BG, BTN_STD_BORDER,
        CARD_BG, CARD_SEL_BG, FontKind, LineBuf, PANEL_BG, TEXT_MUTED, TEXT_WHITE, BtnRect,
        draw_btn, draw_exit_btn, elapsed_ms, fill, rgb, stroke_rect, text, text_centered,
    },
};
use cyd_game_billiard::game::*;
use embedded_graphics::{
    pixelcolor::{Rgb565, RgbColor},
    prelude::Point,
};
use esp_hal::time::Instant;
use esp_println::println;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("BILLIARD PANIC: {:?}", info);
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!(
    "0.1.0",
    "cyd-game-billiard",
    "00:00:00",
    "2026-12-16",
    "5.5.6",
    64 * 1024,
    0,
    u16::MAX,
    0
);

const SAVE_FILE: &str = "BILLIARD.SAV";

// ── Розкладка екрана ─────────────────────────────────────────────────────────

const HUD_H: i32 = 22;
const TABLE_X: i32 = 8;
const TABLE_Y: i32 = 34;
const TABLE_W: i32 = 304;
const TABLE_H: i32 = 160;
const RAIL_PX: i32 = 8;
const CLOTH_X: i32 = TABLE_X + RAIL_PX; // 16
const CLOTH_Y: i32 = TABLE_Y + RAIL_PX; // 42
const CLOTH_W_PX: i32 = CLOTH_W / MP; // 288
const CLOTH_H_PX: i32 = CLOTH_H / MP; // 144
const BALL_R_PX: i32 = BALL_R / MP; // 6

const HANDLE_W: i32 = 10;
const HANDLE_X: i32 = SCREEN_W - HANDLE_W; // 310
const HANDLE_Y: i32 = (SCREEN_H - 56) / 2;
const HANDLE_H: i32 = 56;
const DRAWER_W: i32 = 240;
/// Зона біля правого краю, з якої починається свайп/тап шухляди (мертва зона тача ~10–20 px).
const EDGE_ZONE: i32 = 24;
const DRAWER_X0: i32 = SCREEN_W - DRAWER_W; // 80

const TRAY_RECT: Rect = Rect { x: 4, y: 200, w: 300, h: 22 };
const HINT_RECT: Rect = Rect { x: 50, y: 222, w: 220, h: 14 };
const BANNER_RECT: Rect = Rect { x: 100, y: 92, w: 120, h: 26 };
const OVER_RECT: Rect = Rect { x: 48, y: 72, w: 224, h: 104 };

// ── Палітра ──────────────────────────────────────────────────────────────────

const C_HUD_BG: Rgb565 = rgb(16, 20, 30);
const C_HUD_LINE: Rgb565 = rgb(46, 58, 82);
const C_FLOOR_TOP: Rgb565 = rgb(30, 24, 22);
const C_FLOOR_BOT: Rgb565 = rgb(14, 12, 12);
const C_FLOOR_SHADOW: Rgb565 = rgb(8, 7, 7);
const C_RAIL_HI: Rgb565 = rgb(156, 106, 58);
const C_RAIL_TOP: Rgb565 = rgb(122, 80, 42);
const C_RAIL_MID: Rgb565 = rgb(94, 60, 30);
const C_RAIL_GRAIN: Rgb565 = rgb(72, 44, 20);
const C_RAIL_LOW: Rgb565 = rgb(52, 32, 16);
const C_POCKET: Rgb565 = rgb(6, 6, 8);
const C_POCKET_RIM: Rgb565 = rgb(58, 44, 34);
const C_CLOTH_TOP: Rgb565 = rgb(24, 112, 62);
const C_CLOTH_BOT: Rgb565 = rgb(14, 78, 44);
const C_CHALK: Rgb565 = rgb(70, 146, 222);
const C_FERRULE: Rgb565 = rgb(238, 236, 228);
const C_WOOD: Rgb565 = rgb(198, 142, 74);
const C_WRAP: Rgb565 = rgb(52, 34, 24);

const BALL_BASE: [Rgb565; 16] = [
    rgb(244, 238, 222), // 0 — біток
    rgb(248, 206, 40),  // 1
    rgb(30, 80, 214),   // 2
    rgb(214, 44, 36),   // 3
    rgb(120, 50, 176),  // 4
    rgb(244, 130, 34),  // 5
    rgb(30, 156, 62),   // 6
    rgb(140, 34, 34),   // 7
    rgb(26, 26, 32),    // 8
    rgb(248, 206, 40),  // 9
    rgb(30, 80, 214),   // 10
    rgb(214, 44, 36),   // 11
    rgb(120, 50, 176),  // 12
    rgb(244, 130, 34),  // 13
    rgb(30, 156, 62),   // 14
    rgb(140, 34, 34),   // 15
];
const BALL_SHADES: [i32; 5] = [38, 58, 78, 100, 122];

// ── Прямокутники / dirty-rect ────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    const EMPTY: Rect = Rect { x: 0, y: 0, w: 0, h: 0 };

    #[inline]
    fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    #[inline]
    fn intersects(&self, o: Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    fn union(&self, o: Rect) -> Rect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return *self;
        }
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    fn clip_to(&self, o: Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        if x1 <= x0 || y1 <= y0 {
            Rect::EMPTY
        } else {
            Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
        }
    }

}

const GAME_AREA: Rect = Rect { x: 0, y: HUD_H, w: SCREEN_W, h: SCREEN_H - HUD_H };
const FULL_RECT: Rect = Rect { x: 0, y: 0, w: SCREEN_W, h: SCREEN_H };

struct Dirty {
    r: [Rect; 40],
    n: usize,
}

impl Dirty {
    fn new() -> Self {
        Self { r: [Rect::EMPTY; 40], n: 0 }
    }

    fn add(&mut self, rc: Rect) {
        if rc.is_empty() || self.n >= self.r.len() {
            return;
        }
        self.r[self.n] = rc;
        self.n += 1;
    }

    /// Злиття прямокутників, що перетинаються, поки є що зливати.
    fn merge(&mut self) -> usize {
        let mut changed = true;
        while changed {
            changed = false;
            let mut i = 0;
            while i < self.n {
                let mut j = i + 1;
                while j < self.n {
                    if self.r[i].intersects(self.r[j]) {
                        self.r[i] = self.r[i].union(self.r[j]);
                        self.r[j] = self.r[self.n - 1];
                        self.n -= 1;
                        changed = true;
                    } else {
                        j += 1;
                    }
                }
                i += 1;
            }
        }
        self.n
    }
}

// ── Кліповані примітиви ──────────────────────────────────────────────────────

#[inline]
fn put_px_cl(x: i32, y: i32, c: Rgb565, cl: Rect) {
    if x >= cl.x && x < cl.x + cl.w && y >= cl.y && y < cl.y + cl.h {
        fb_mut()[(y as usize) * (SCREEN_W as usize) + (x as usize)] = c;
    }
}

fn fill_cl(x: i32, y: i32, w: i32, h: i32, c: Rgb565, cl: Rect) {
    let x0 = x.max(cl.x);
    let y0 = y.max(cl.y);
    let x1 = (x + w).min(cl.x + cl.w);
    let y1 = (y + h).min(cl.y + cl.h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let fb = fb_mut();
    for py in y0..y1 {
        let row = (py as usize) * (SCREEN_W as usize);
        for px in x0..x1 {
            fb[row + px as usize] = c;
        }
    }
}

fn line_cl(mut x0: i32, mut y0: i32, x1: i32, y1: i32, c: Rgb565, cl: Rect) {
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        put_px_cl(x0, y0, c, cl);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

fn ring_cl(cx: i32, cy: i32, r: i32, c: Rgb565, cl: Rect) {
    // коло радіуса r (товщина 1) — по 8 октантах
    let mut x = r;
    let mut y = 0;
    let mut err = 1 - r;
    while x >= y {
        put_px_cl(cx + x, cy + y, c, cl);
        put_px_cl(cx + y, cy + x, c, cl);
        put_px_cl(cx - y, cy + x, c, cl);
        put_px_cl(cx - x, cy + y, c, cl);
        put_px_cl(cx - x, cy - y, c, cl);
        put_px_cl(cx - y, cy - x, c, cl);
        put_px_cl(cx + y, cy - x, c, cl);
        put_px_cl(cx + x, cy - y, c, cl);
        y += 1;
        if err < 0 {
            err += 2 * y + 1;
        } else {
            x -= 1;
            err += 2 * (y - x) + 1;
        }
    }
}

fn disc_cl(cx: i32, cy: i32, r: i32, c: Rgb565, cl: Rect) {
    for dy in -r..=r {
        let mut hw = 0;
        while (hw + 1) * (hw + 1) + dy * dy <= r * r {
            hw += 1;
        }
        let y = cy + dy;
        if y >= cl.y && y < cl.y + cl.h {
            fill_cl(cx - hw, y, 2 * hw + 1, 1, c, cl);
        }
    }
}

// ── Кольори та статичний фон столу ───────────────────────────────────────────

fn scale_col(c: Rgb565, pct: i32) -> Rgb565 {
    let r = (c.r() as i32 * pct / 100).clamp(0, 31) as u8;
    let g = (c.g() as i32 * pct / 100).clamp(0, 63) as u8;
    let b = (c.b() as i32 * pct / 100).clamp(0, 31) as u8;
    Rgb565::new(r, g, b)
}

fn lerp_col(a: Rgb565, b: Rgb565, t: i32) -> Rgb565 {
    // t: 0..256
    let r = a.r() as i32 + ((b.r() as i32 - a.r() as i32) * t) / 256;
    let g = a.g() as i32 + ((b.g() as i32 - a.g() as i32) * t) / 256;
    let bl = a.b() as i32 + ((b.b() as i32 - a.b() as i32) * t) / 256;
    Rgb565::new(r.clamp(0, 31) as u8, g.clamp(0, 63) as u8, bl.clamp(0, 31) as u8)
}

fn cloth_at(px: i32, py: i32) -> Rgb565 {
    let lx = px - CLOTH_X;
    let ly = py - CLOTH_Y;
    let t = (ly * 256 / CLOTH_H_PX).clamp(0, 255);
    let c = lerp_col(C_CLOTH_TOP, C_CLOTH_BOT, t);
    let edge = lx.min(CLOTH_W_PX - 1 - lx).min(ly).min(CLOTH_H_PX - 1 - ly);
    if edge < 3 {
        scale_col(c, 74)
    } else if edge < 6 {
        scale_col(c, 86)
    } else if edge < 11 {
        scale_col(c, 94)
    } else {
        c
    }
}

fn pocket_px(px: i32, py: i32) -> Option<Rgb565> {
    for &(wx, wy) in POCKETS.iter() {
        let cx = CLOTH_X + wx / MP;
        let cy = CLOTH_Y + wy / MP;
        let dx = px - cx;
        let dy = py - cy;
        let q = dx * dx * 81 + dy * dy * 121;
        if q < 9801 {
            return Some(if q > 6400 && dy < 0 { C_POCKET_RIM } else { C_POCKET });
        }
    }
    None
}

fn rail_px(px: i32, py: i32) -> Rgb565 {
    let dx = px - TABLE_X;
    let dy = py - TABLE_Y;
    let dr = TABLE_X + TABLE_W - 1 - px;
    let db = TABLE_Y + TABLE_H - 1 - py;
    let d = dx.min(dr).min(dy).min(db);
    if d == 0 {
        if dy == 0 || dx == 0 { C_RAIL_HI } else { C_RAIL_TOP }
    } else if d <= 1 {
        C_RAIL_TOP
    } else if d >= 6 {
        C_RAIL_LOW
    } else if (px * 3 + py * 7) & 7 == 0 {
        C_RAIL_GRAIN
    } else {
        C_RAIL_MID
    }
}

fn floor_px(px: i32, py: i32) -> Rgb565 {
    let _ = px;
    let y0 = TABLE_Y + TABLE_H;
    if py >= y0 && py < y0 + 4 {
        return C_FLOOR_SHADOW;
    }
    let t = ((py - HUD_H) * 256 / (SCREEN_H - HUD_H)).clamp(0, 255);
    lerp_col(C_FLOOR_TOP, C_FLOOR_BOT, t)
}

fn bg_px(px: i32, py: i32) -> Rgb565 {
    if py < HUD_H {
        return C_HUD_BG;
    }
    if px >= CLOTH_X && px < CLOTH_X + CLOTH_W_PX && py >= CLOTH_Y && py < CLOTH_Y + CLOTH_H_PX {
        if let Some(c) = pocket_px(px, py) {
            return c;
        }
        return cloth_at(px, py);
    }
    if px >= TABLE_X && px < TABLE_X + TABLE_W && py >= TABLE_Y && py < TABLE_Y + TABLE_H {
        if let Some(c) = pocket_px(px, py) {
            return c;
        }
        return rail_px(px, py);
    }
    floor_px(px, py)
}

fn paint_bg(cl: Rect) {
    let c = cl.clip_to(FULL_RECT);
    if c.is_empty() {
        return;
    }
    let fb = fb_mut();
    for py in c.y..c.y + c.h {
        let row = (py as usize) * (SCREEN_W as usize);
        for px in c.x..c.x + c.w {
            fb[row + px as usize] = bg_px(px, py);
        }
    }
}

// ── Спрайти куль ─────────────────────────────────────────────────────────────

static mut BALL_SPR: [Rgb565; 16 * 169] = [Rgb565::BLACK; 16 * 169];

fn init_sprites() {
    let spr = unsafe { &mut *core::ptr::addr_of_mut!(BALL_SPR) };
    for num in 0..16usize {
        let base = BALL_BASE[num];
        let striped = (9..=15).contains(&num);
        for dy in -6i32..=6 {
            for dx in -6i32..=6 {
                let idx = ((dy + 6) * 13 + (dx + 6)) as usize;
                if dx * dx + dy * dy > 36 {
                    spr[num * 169 + idx] = Rgb565::BLACK;
                    continue;
                }
                let nx = dx * 1000 / 6;
                let ny = dy * 1000 / 6;
                let nz2 = 1_000_000 - nx * nx - ny * ny;
                let nz = if nz2 > 0 { isqrt32(nz2 as u32) } else { 0 };
                // світло зверху-зліва-спереду
                let dot = (nx * -450 + ny * -550 + nz * 700) / 1000;
                let mut inten = 300 + 600 * dot.clamp(0, 1000) / 1000;
                if dot > 800 {
                    inten += (dot - 800) * 3;
                }
                if nz < 300 {
                    // затемнення обідка сфери
                    inten = inten * (nz + 450) / 750;
                }
                let mut lvl = (inten / 260).clamp(0, 4) as usize;
                let col = if striped && ny.abs() < 420 {
                    if lvl < 1 {
                        lvl = 1;
                    }
                    scale_col(C_FERRULE, BALL_SHADES[lvl])
                } else if num == 0 && (dx - 2) * (dx - 2) + (dy - 2) * (dy - 2) <= 2 {
                    scale_col(rgb(214, 50, 40), BALL_SHADES[lvl.max(1)])
                } else {
                    scale_col(base, BALL_SHADES[lvl])
                };
                spr[num * 169 + idx] = col;
            }
        }
    }
}

fn ball_screen(b: &Ball) -> (i32, i32) {
    (CLOTH_X + b.x / MP, CLOTH_Y + b.y / MP)
}

fn draw_ball_cl(num: u8, cx: i32, cy: i32, anim: u8, cl: Rect) {
    let r = match anim {
        0 => 6,
        1 => 5,
        2 => 4,
        3 => 3,
        _ => return,
    };
    if cx + r + 1 < cl.x || cx - r > cl.x + cl.w || cy + r + 1 < cl.y || cy - r > cl.y + cl.h {
        return;
    }
    let spr = unsafe { &*core::ptr::addr_of!(BALL_SPR) };
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let (sx, sy) = if r == 6 {
                (dx, dy)
            } else {
                ((dx * 6 / r).clamp(-6, 6), (dy * 6 / r).clamp(-6, 6))
            };
            let c = spr[(num as usize) * 169 + ((sy + 6) * 13 + (sx + 6)) as usize];
            put_px_cl(cx + dx, cy + dy, c, cl);
        }
    }
}

fn draw_ball_shadow_cl(cx: i32, cy: i32, anim: u8, cl: Rect) {
    if anim >= 3 {
        return;
    }
    let sx = cx + 2;
    let sy = cy + 3;
    for dy in -3i32..=3 {
        for dx in -5i32..=5 {
            if dx * dx * 9 + dy * dy * 25 > 225 {
                continue;
            }
            let px = sx + dx;
            let py = sy + dy;
            if !(px >= CLOTH_X
                && px < CLOTH_X + CLOTH_W_PX
                && py >= CLOTH_Y
                && py < CLOTH_Y + CLOTH_H_PX)
            {
                continue;
            }
            put_px_cl(px, py, scale_col(cloth_at(px, py), 46), cl);
        }
    }
}

// ── Кій, лінія прицілу, ретикул ──────────────────────────────────────────────

fn dir_unit_q16(dir: (i32, i32)) -> (i64, i64) {
    let l2 = (dir.0 as i64) * (dir.0 as i64) + (dir.1 as i64) * (dir.1 as i64);
    if l2 == 0 {
        return (0, 0);
    }
    let l = isqrt64(l2 as u64).max(1) as i64;
    (dir.0 as i64 * 65536 / l, dir.1 as i64 * 65536 / l)
}

fn draw_cue_shadow_cl(cue_x: i32, cue_y: i32, ux: i64, uy: i64, power: u8, cl: Rect) {
    let pull = 2 + (power as i32) * 10 / 100;
    let len = 112 - pull / 2;
    let start_d = BALL_R_PX + pull;
    for s in 0..len {
        let d = (start_d + s) as i64;
        let bx = cue_x - ((ux * d) >> 16) as i32 + 3;
        let by = cue_y - ((uy * d) >> 16) as i32 + 4;
        // тінь 2 px — коротка перпендикулярна лінія
        put_px_cl(bx, by, scale_col_at(bx, by), cl);
    }
}

fn scale_col_at(px: i32, py: i32) -> Rgb565 {
    if px >= CLOTH_X && px < CLOTH_X + CLOTH_W_PX && py >= CLOTH_Y && py < CLOTH_Y + CLOTH_H_PX {
        scale_col(cloth_at(px, py), 52)
    } else {
        scale_col(bg_px(px, py), 60)
    }
}

fn draw_cue_cl(cue_x: i32, cue_y: i32, ux: i64, uy: i64, power: u8, cl: Rect) {
    let pull = 2 + (power as i32) * 10 / 100;
    let len = 112 - pull / 2;
    let start_d = BALL_R_PX + pull;
    // перпендикуляр (одиничний, Q16)
    let pxv = -uy;
    let pyv = ux;
    for s in 0..len {
        let d = (start_d + s) as i64;
        let bx = cue_x - ((ux * d) >> 16) as i32;
        let by = cue_y - ((uy * d) >> 16) as i32;
        let t = 2 + s * 7 / len; // товщина 2..9
        let half = t / 2;
        let (base, wrap) = if s < 2 {
            (C_CHALK, false)
        } else if s < 8 {
            (C_FERRULE, false)
        } else if s >= len - 22 {
            (C_WRAP, true)
        } else {
            (C_WOOD, false)
        };
        for k in -half..=half {
            let kk = if half > 0 { k * 4 / half } else { 0 }; // -4..4
            let pct = if kk <= -3 {
                138
            } else if kk <= 0 {
                108
            } else if kk <= 2 {
                82
            } else {
                58
            };
            let _ = wrap;
            let c = scale_col(base, pct);
            let x = bx + ((pxv * k as i64) >> 16) as i32;
            let y = by + ((pyv * k as i64) >> 16) as i32;
            put_px_cl(x, y, c, cl);
        }
    }
}

/// Ретикул у точці дотику (якір).
fn draw_reticle_cl(x: i32, y: i32, legal: bool, tick: u32, cl: Rect) {
    let c = if legal { ACCENT_GOLD } else { ACCENT_RED };
    ring_cl(x, y, 3, c, cl);
    let pulse = 5 + ((tick / 8) & 1) as i32;
    ring_cl(x, y, pulse, if legal { ACCENT_CYAN } else { ACCENT_RED }, cl);
    put_px_cl(x, y, TEXT_WHITE, cl);
    // 4 рисочки
    for k in 1..=3 {
        put_px_cl(x + k, y, c, cl);
        put_px_cl(x - k, y, c, cl);
        put_px_cl(x, y + k, c, cl);
        put_px_cl(x, y - k, c, cl);
    }
}

/// Точка першого контакту бітка з перешкодою (у світових міліпікселях) та індекс кулі.
fn aim_hit(game: &Game, ux: i64, uy: i64) -> (i32, i32, i32) {
    let cue = &game.balls[CUE];
    let mut best_ball = -1i32;
    // борти (відступ R)
    let tx = if ux > 0 {
        ((CLOTH_W - BALL_R - cue.x) as i64 * 65536) / ux
    } else if ux < 0 {
        ((BALL_R - cue.x) as i64 * 65536) / ux
    } else {
        i64::MAX / 4
    };
    let ty = if uy > 0 {
        ((CLOTH_H - BALL_R - cue.y) as i64 * 65536) / uy
    } else if uy < 0 {
        ((BALL_R - cue.y) as i64 * 65536) / uy
    } else {
        i64::MAX / 4
    };
    let mut best_t = tx.min(ty).max(0);
    // кулі
    let rr = BALL_D as i64;
    for k in 1..MAX_BALLS {
        let b = &game.balls[k];
        if b.potted {
            continue;
        }
        let dx = (b.x - cue.x) as i64;
        let dy = (b.y - cue.y) as i64;
        let proj = (dx * ux + dy * uy) / 65536;
        if proj <= 0 {
            continue;
        }
        let perp2 = dx * dx + dy * dy - proj * proj;
        let rr2 = rr * rr;
        if perp2 >= rr2 {
            continue;
        }
        let t = proj - isqrt64((rr2 - perp2) as u64) as i64;
        if t > 0 && t < best_t {
            best_t = t;
            best_ball = k as i32;
        }
    }
    let hx = cue.x + (ux * best_t / 65536) as i32;
    let hy = cue.y + (uy * best_t / 65536) as i32;
    (hx, hy, best_ball)
}

fn draw_aim_cl(ui: &Ui, game: &Game, cl: Rect) {
    if ui.aim == 0 {
        return;
    }
    let legal = ui.anchor_ball != 0 && game.is_legal_target(ui.anchor_ball);
    draw_reticle_cl(ui.anchor_x, ui.anchor_y, legal, game.tick_n, cl);
    if ui.aim != 1 || ui.power == 0 || (ui.dir.0 == 0 && ui.dir.1 == 0) {
        return;
    }
    let (ux, uy) = dir_unit_q16(ui.dir);
    if ux == 0 && uy == 0 {
        return;
    }
    let cue = &game.balls[CUE];
    let (csx, csy) = ball_screen(cue);

    // лінія прицілу + ghost
    if ui.line {
        let (hx, hy, hb) = aim_hit(game, ux, uy);
        let hsx = CLOTH_X + hx / MP;
        let hsy = CLOTH_Y + hy / MP;
        // пунктир
        let n = ((hsx - csx).abs().max((hsy - csy).abs())).max(1);
        let mut i = 0;
        while i <= n {
            if (i / 4) % 2 == 0 {
                let x = csx + (hsx - csx) * i / n;
                let y = csy + (hsy - csy) * i / n;
                put_px_cl(x, y, TEXT_MUTED, cl);
            }
            i += 1;
        }
        if hb > 0 {
            // контур ghost-кулі
            ring_cl(hsx, hsy, BALL_R_PX, ACCENT_CYAN, cl);
            // напрямок руху цілі
            let b = &game.balls[hb as usize];
            let bsx = CLOTH_X + b.x / MP;
            let bsy = CLOTH_Y + b.y / MP;
            let ddx = bsx - hsx;
            let ddy = bsy - hsy;
            let dl = isqrt64(((ddx * ddx + ddy * ddy) as u64).max(1)) as i32;
            if dl > 0 {
                let ex = bsx + ddx * 26 / dl;
                let ey = bsy + ddy * 26 / dl;
                line_cl(bsx, bsy, ex, ey, ACCENT_CYAN, cl);
            }
        }
    }

    draw_cue_shadow_cl(csx, csy, ux, uy, ui.power, cl);
    draw_cue_cl(csx, csy, ux, uy, ui.power, cl);
}

// ── Трей забитих, банер, підказки, HUD ───────────────────────────────────────

fn tray_mask(game: &Game) -> u16 {
    let mut m = 0u16;
    for n in 1..MAX_BALLS {
        let b = &game.balls[n];
        if b.potted {
            m |= 1u16 << (n - 1);
        }
    }
    m
}

fn draw_tray_cl(game: &Game, cl: Rect) {
    let mask = tray_mask(game);
    let mut k = 0i32;
    for n in 1..16u8 {
        if (mask & (1u16 << (n - 1))) == 0 {
            continue;
        }
        let cx = 12 + k * 12;
        let cy = TRAY_RECT.y + 11;
        disc_cl(cx, cy, 4, BALL_BASE[n as usize], cl);
        put_px_cl(cx - 1, cy - 1, scale_col(BALL_BASE[n as usize], 140), cl);
        k += 1;
        if cx > TRAY_RECT.x + TRAY_RECT.w - 12 {
            break;
        }
    }
}

fn draw_banner_cl(game: &Game, cl: Rect) {
    if game.banner == BN_NONE || game.banner_ttl == 0 {
        return;
    }
    let txt = banner_text(game.banner);
    let col = match game.banner {
        BN_FOUL => ACCENT_RED,
        BN_POT => ACCENT_GREEN,
        _ => TEXT_MUTED,
    };
    let r = BANNER_RECT;
    fill_cl(r.x, r.y, r.w, r.h, BG_DEEP, cl);
    fill_cl(r.x, r.y, r.w, 1, col, cl);
    fill_cl(r.x, r.y + r.h - 1, r.w, 1, col, cl);
    fill_cl(r.x, r.y, 1, r.h, col, cl);
    fill_cl(r.x + r.w - 1, r.y, 1, r.h, col, cl);
    text_centered(160, r.y + 5, txt, FontKind::Bold, TEXT_WHITE);
}

fn winner_text(game: &Game) -> &'static str {
    match game.winner {
        0 => "P1 WINS",
        1 => {
            if game.cpu > 0 {
                "CPU WINS"
            } else {
                "P2 WINS"
            }
        }
        2 => "DRAW",
        _ => "",
    }
}

fn draw_over_cl(game: &Game, cl: Rect) {
    let r = OVER_RECT;
    fill_cl(r.x, r.y, r.w, r.h, BG_DEEP, cl);
    fill_cl(r.x, r.y, r.w, 1, ACCENT_GOLD, cl);
    fill_cl(r.x, r.y + r.h - 1, r.w, 1, ACCENT_GOLD, cl);
    fill_cl(r.x, r.y, 1, r.h, ACCENT_GOLD, cl);
    fill_cl(r.x + r.w - 1, r.y, 1, r.h, ACCENT_GOLD, cl);
    text_centered(160, r.y + 8, "GAME OVER", FontKind::Small, TEXT_MUTED);
    text_centered(160, r.y + 22, winner_text(game), FontKind::Bold, ACCENT_GOLD);
    let mut lb = LineBuf::<40>::new();
    let _ = write!(lb, "SHOTS {}  STREAK {}", game.shots, game.max_streak);
    text_centered(160, r.y + 50, lb.as_str(), FontKind::Small, TEXT_WHITE);
    let (a, b) = game.scores();
    let mut lb2 = LineBuf::<40>::new();
    let _ = write!(lb2, "SCORE {} : {}", a, b);
    text_centered(160, r.y + 64, lb2.as_str(), FontKind::Small, TEXT_WHITE);
    text_centered(160, r.y + 84, "TAP TO PLAY AGAIN", FontKind::Small, ACCENT_CYAN);
}

fn draw_hint_cl(ui: &Ui, game: &Game, _cl: Rect) {
    if !(game.phase == PH_BALL_IN_HAND || ui.aim == 2) {
        return;
    }
    let txt = if game.phase == PH_BALL_IN_HAND {
        "DRAG CUE BALL, TAP TO PLACE"
    } else {
        "TAP WHERE TO PULL"
    };
    let mut lb = LineBuf::<40>::new();
    let _ = write!(lb, "{}", txt);
    text_centered(160, HINT_RECT.y + 2, lb.as_str(), FontKind::Small, TEXT_MUTED);
}

fn ball_rect(b: &Ball) -> Rect {
    if b.potted && b.pot_anim >= 4 {
        return Rect::EMPTY;
    }
    let (sx, sy) = ball_screen(b);
    Rect { x: sx - 7, y: sy - 7, w: 16, h: 15 }
}

fn aim_rect(ui: &Ui, game: &Game) -> Rect {
    if ui.aim == 0 {
        return Rect::EMPTY;
    }
    let mut r = Rect { x: ui.anchor_x - 10, y: ui.anchor_y - 10, w: 20, h: 20 };
    if ui.aim == 1 && ui.power > 0 && (ui.dir.0 != 0 || ui.dir.1 != 0) {
        let cue = &game.balls[CUE];
        let (csx, csy) = ball_screen(cue);
        let (ux, uy) = dir_unit_q16(ui.dir);
        let len = 126 + (ui.power as i32) * 10 / 100;
        let bx = csx - ((ux * len as i64) >> 16) as i32;
        let by = csy - ((uy * len as i64) >> 16) as i32;
        let stick = Rect {
            x: bx.min(csx) - 14,
            y: by.min(csy) - 14,
            w: (bx - csx).abs() + 28,
            h: (by - csy).abs() + 28,
        };
        r = r.union(stick);
        if ui.line {
            let (hx, hy, _) = aim_hit(game, ux, uy);
            let hsx = CLOTH_X + hx / MP;
            let hsy = CLOTH_Y + hy / MP;
            let line = Rect {
                x: hsx.min(csx) - 26,
                y: hsy.min(csy) - 26,
                w: (hsx - csx).abs() + 52,
                h: (hsy - csy).abs() + 52,
            };
            r = r.union(line);
        }
    }
    r
}

fn draw_hud(ui: &Ui, game: &Game) {
    fill(0, 0, SCREEN_W as u32, HUD_H as u32, C_HUD_BG);
    fill(0, HUD_H - 1, SCREEN_W as u32, 1, C_HUD_LINE);

    // гравець
    let who = if game.turn == 0 {
        "P1"
    } else if game.cpu > 0 {
        "CPU"
    } else {
        "P2"
    };
    let col = if game.turn == 0 { ACCENT_CYAN } else { ACCENT_GOLD };
    fill(3, 3, 46, 16, CARD_BG);
    stroke_rect(3, 3, 46, 16, col);
    text_centered(26, 6, who, FontKind::Small, col);

    // прогрес-бар сили (по центру)
    let bx = 76;
    let by = 6;
    let bw = 168;
    let bh = 10;
    fill(bx, by, bw as u32, bh as u32, C_HUD_BG);
    stroke_rect(bx, by, bw as u32, bh as u32, C_HUD_LINE);
    if ui.aim != 0 && ui.power > 0 {
        let w = ((bw - 2) as i32 * ui.power as i32 / 100).max(1);
        let c = if ui.power < 40 {
            ACCENT_GREEN
        } else if ui.power < 75 {
            ACCENT_GOLD
        } else {
            ACCENT_RED
        };
        fill(bx + 1, by + 1, w as u32, (bh - 2) as u32, c);
    }
    for k in 1..4 {
        let x = bx + bw * k / 4;
        fill(x, by + 1, 1, 3, C_HUD_LINE);
        fill(x, by + bh - 4, 1, 3, C_HUD_LINE);
    }

    // рахунок праворуч
    let mut lb = LineBuf::<24>::new();
    match game.mode {
        Mode::Practice => {
            let _ = write!(lb, "{}/15  S{}", game.pl[0].pots, game.shots);
        }
        _ => {
            let (a, b) = game.scores();
            let _ = write!(lb, "{} - {}", a, b);
        }
    }
    let sw = (lb.as_str().len() as i32) * 6;
    text((SCREEN_W - 4 - sw).max(52), 6, lb.as_str(), FontKind::Small, TEXT_WHITE);

    // маленький значок кольору режиму між бейджем і баром
    let _ = ACCENT_GOLD;
}

// ── Шухляда меню (правий край) ───────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    SetMode(u8),
    SetCpu(u8),
    ToggleSmart,
    ToggleLine,
    ToggleTaptap,
    NewGame,
    ToggleDemo,
    Exit,
    Close,
    None,
}

fn mode_btn(i: usize) -> BtnRect {
    let row = i / 3;
    let col = i % 3;
    BtnRect::new(DRAWER_X0 + 4 + col as i32 * 77, 24 + row as i32 * 18, 74, 16)
}

fn cpu_btn(i: usize) -> BtnRect {
    BtnRect::new(DRAWER_X0 + 4 + i as i32 * 57, 86, 55, 16)
}

fn toggle_btn(i: usize) -> BtnRect {
    BtnRect::new(DRAWER_X0 + 4 + i as i32 * 77, 106, 74, 16)
}

fn action_btn(i: usize) -> BtnRect {
    BtnRect::new(DRAWER_X0 + 4 + i as i32 * 77, 128, 74, 20)
}

fn drawer_hit(p: Point, _ui: &Ui) -> Act {
    for i in 0..Mode::COUNT {
        if mode_btn(i).contains(p) {
            return Act::SetMode(i as u8);
        }
    }
    for i in 0..4 {
        if cpu_btn(i).contains(p) {
            return Act::SetCpu(i as u8);
        }
    }
    for i in 0..3 {
        if toggle_btn(i).contains(p) {
            return match i {
                0 => Act::ToggleSmart,
                1 => Act::ToggleLine,
                _ => Act::ToggleTaptap,
            };
        }
    }
    for i in 0..3 {
        if action_btn(i).contains(p) {
            return match i {
                0 => Act::NewGame,
                1 => Act::ToggleDemo,
                _ => Act::Exit,
            };
        }
    }
    if p.x < DRAWER_X0 {
        return Act::Close;
    }
    Act::None
}

fn draw_drawer(ui: &Ui, game: &Game) {
    let x0 = SCREEN_W - ui.drawer_x;
    let cl = Rect { x: x0, y: 0, w: ui.drawer_x, h: SCREEN_H };
    fill_cl(x0, 0, ui.drawer_x, SCREEN_H, PANEL_BG, cl);
    fill_cl(x0, 0, 1, SCREEN_H, rgb(70, 88, 120), cl);
    fill_cl(x0 + 1, 0, 1, SCREEN_H, rgb(36, 46, 66), cl);
    if ui.drawer_x < DRAWER_W {
        return;
    }
    // вміст (тільки коли шухляда повністю відкрита)
    text_centered(200, 4, "BILLIARD", FontKind::Bold, ACCENT_GOLD);

    for i in 0..Mode::COUNT {
        let m = Mode::from_index(i);
        let sel = i == ui.sel_mode;
        let r = mode_btn(i);
        draw_btn(
            r,
            m.name(),
            FontKind::Small,
            if sel { CARD_SEL_BG } else { BTN_STD_BG },
            if sel { ACCENT_GOLD } else { TEXT_WHITE },
            if sel { ACCENT_GOLD } else { BTN_STD_BORDER },
        );
    }
    text(
        DRAWER_X0 + 4,
        62,
        Mode::from_index(ui.sel_mode).hint(),
        FontKind::Small,
        TEXT_MUTED,
    );

    text(DRAWER_X0 + 4, 76, "OPPONENT", FontKind::Small, TEXT_MUTED);
    for i in 0..4usize {
        let sel = i as u8 == ui.sel_cpu;
        let r = cpu_btn(i);
        let lbl = ["2P", "EASY", "NORMAL", "HARD"][i];
        draw_btn(
            r,
            lbl,
            FontKind::Small,
            if sel { CARD_SEL_BG } else { BTN_STD_BG },
            if sel { ACCENT_GOLD } else { TEXT_WHITE },
            if sel { ACCENT_GOLD } else { BTN_STD_BORDER },
        );
    }

    let toggles = [
        ("SMART", ui.smart),
        ("LINE", ui.line),
        ("TAPTAP", ui.taptap),
    ];
    for (i, (lbl, on)) in toggles.iter().enumerate() {
        let r = toggle_btn(i);
        draw_btn(
            r,
            lbl,
            FontKind::Small,
            if *on { rgb(36, 110, 76) } else { BTN_STD_BG },
            if *on { TEXT_WHITE } else { TEXT_MUTED },
            if *on { ACCENT_GREEN } else { BTN_STD_BORDER },
        );
    }

    draw_btn(
        action_btn(0),
        "NEW",
        FontKind::Small,
        rgb(40, 84, 130),
        TEXT_WHITE,
        ACCENT_CYAN,
    );
    let demo_bg = if ui.demo {
        rgb(36, 134, 86)
    } else {
        BTN_STD_BG
    };
    draw_btn(
        action_btn(1),
        "DEMO",
        FontKind::Small,
        demo_bg,
        TEXT_WHITE,
        if ui.demo { ACCENT_GREEN } else { BTN_STD_BORDER },
    );
    draw_exit_btn(action_btn(2), FontKind::Small);

    // рекорди
    let mut lb = LineBuf::<48>::new();
    let _ = write!(lb, "BEST STREAK {}", ui.best_streak);
    text(DRAWER_X0 + 4, 154, lb.as_str(), FontKind::Small, TEXT_WHITE);
    let mut lb2 = LineBuf::<48>::new();
    let _ = write!(lb2, "PRACTICE MIN SHOTS {}", ui.min_shots);
    text(DRAWER_X0 + 4, 166, lb2.as_str(), FontKind::Small, TEXT_WHITE);
    let mut lb3 = LineBuf::<48>::new();
    let _ = write!(lb3, "MODE {}  PLAYER {}", game.mode.name(), game.shots);
    text(DRAWER_X0 + 4, 178, lb3.as_str(), FontKind::Small, TEXT_MUTED);

    text(DRAWER_X0 + 4, 198, "TAP BALL - DRAG - RELEASE", FontKind::Small, TEXT_MUTED);
    text(DRAWER_X0 + 4, 210, "SWIPE RIGHT EDGE = MENU", FontKind::Small, TEXT_MUTED);
    text(DRAWER_X0 + 4, 222, "TAP THIS SIDE TO CLOSE", FontKind::Small, TEXT_MUTED);
}

/// Язичок на правому краю (єдине, що видно від меню під час гри).
fn draw_handle() {
    fill(HANDLE_X, HANDLE_Y, HANDLE_W as u32, HANDLE_H as u32, PANEL_BG);
    fill(HANDLE_X, HANDLE_Y, 1, HANDLE_H as u32, ACCENT_GOLD);
    fill(HANDLE_X, HANDLE_Y, HANDLE_W as u32, 1, ACCENT_GOLD);
    fill(HANDLE_X, HANDLE_Y + HANDLE_H - 1, HANDLE_W as u32, 1, ACCENT_GOLD);
    // три шеврони «<»
    for k in 0..3 {
        let cy = HANDLE_Y + 14 + k * 14;
        for d in 0..3i32 {
            put_px_screen(HANDLE_X + 2 + d, cy - 3 + d, ACCENT_GOLD);
            put_px_screen(HANDLE_X + 2 + d, cy + 3 - d, ACCENT_GOLD);
        }
    }
}

fn put_px_screen(x: i32, y: i32, c: Rgb565) {
    if (0..SCREEN_W).contains(&x) && (0..SCREEN_H).contains(&y) {
        fb_mut()[(y as usize) * (SCREEN_W as usize) + (x as usize)] = c;
    }
}

// ── Сцена ────────────────────────────────────────────────────────────────────

fn draw_scene(ui: &Ui, game: &Game, cl: Rect) {
    // тіні
    for i in 0..MAX_BALLS {
        let b = &game.balls[i];
        if b.potted && b.pot_anim >= 4 {
            continue;
        }
        let (sx, sy) = ball_screen(b);
        draw_ball_shadow_cl(sx, sy, if b.potted { b.pot_anim } else { 0 }, cl);
    }
    // кулі
    for i in 0..MAX_BALLS {
        let b = &game.balls[i];
        if b.potted && b.pot_anim >= 4 {
            continue;
        }
        let (sx, sy) = ball_screen(b);
        draw_ball_cl(b.num, sx, sy, if b.potted { b.pot_anim } else { 0 }, cl);
    }
    draw_aim_cl(ui, game, cl);
    draw_tray_cl(game, cl);
    draw_hint_cl(ui, game, cl);
    draw_banner_cl(game, cl);
    draw_over_cl_if(game, cl);
    if ui.drawer_x == 0 {
        draw_handle();
    }
}

fn draw_over_cl_if(game: &Game, cl: Rect) {
    if game.phase == PH_OVER {
        draw_over_cl(game, cl);
    }
}

fn render_rect(ui: &Ui, game: &Game, cl: Rect) {
    paint_bg(cl);
    draw_scene(ui, game, cl);
}

// ── Стан UI ──────────────────────────────────────────────────────────────────

const DRAG_NONE: u8 = 0;
const DRAG_DRAWER: u8 = 1;
const DRAG_AIM: u8 = 2;
const DRAG_CUE: u8 = 3;

struct Ui {
    demo: bool,
    smart: bool,
    line: bool,
    taptap: bool,
    drawer_x: i32,
    drawer_start: i32,
    // дотик
    sx: i32,
    sy: i32,
    last_x: i32,
    last_y: i32,
    was_down: bool,
    stable: u8,
    drag: u8,
    moved: bool,
    // прицілювання
    aim: u8, // 0 — нічого, 1 — якір/тягнення, 2 — tap-tap чекає другий тап
    anchor_x: i32,
    anchor_y: i32,
    anchor_ball: u8,
    dir: (i32, i32),
    power: u8,
    // вибір у шухляді
    sel_mode: usize,
    sel_cpu: u8,
    // рекорди
    best_streak: u32,
    min_shots: u32,
    // службове
    need_full: bool,
    want_save: bool,
    want_exit: bool,
    touched: bool,
    saved_cpu: u8,
}

impl Ui {
    fn settings(&self) -> u32 {
        (self.sel_mode as u32 & 7)
            | ((self.sel_cpu as u32 & 3) << 3)
            | ((self.smart as u32) << 5)
            | ((self.line as u32) << 6)
            | ((self.taptap as u32) << 7)
    }

    fn save_word(&self) -> u32 {
        (self.best_streak & 0xFFF) | ((self.min_shots & 0xFFF) << 12) | (self.settings() << 24)
    }
}

fn nearest_ball(game: &Game, x: i32, y: i32) -> Option<(u8, i32, i32)> {
    let mut best: Option<(u8, i32, i32, i32)> = None;
    for i in 0..MAX_BALLS {
        let b = &game.balls[i];
        if b.potted {
            continue;
        }
        let (sx, sy) = ball_screen(b);
        let dx = x - sx;
        let dy = y - sy;
        let d2 = dx * dx + dy * dy;
        if d2 <= (BALL_R_PX + 10) * (BALL_R_PX + 10) {
            if best.is_none() || d2 < best.unwrap().3 {
                best = Some((b.num, sx, sy, d2));
            }
        }
    }
    best.map(|b| (b.0, b.1, b.2))
}

/// SMART AIM: підтягнути напрямок до напрямку на ghost-точку дотику в якір.
fn smart_aim_dir(game: &Game, anchor_ball: u8, anchor_x: i32, anchor_y: i32, dir: (i32, i32)) -> (i32, i32) {
    if anchor_ball == 0 || anchor_ball > 15 {
        return dir;
    }
    let tb = &game.balls[anchor_ball as usize];
    if tb.potted {
        return dir;
    }
    let ax = (anchor_x - CLOTH_X) * MP;
    let ay = (anchor_y - CLOTH_Y) * MP;
    let nx = (tb.x - ax) as i64;
    let ny = (tb.y - ay) as i64;
    let nl2 = nx * nx + ny * ny;
    if nl2 == 0 {
        return dir;
    }
    let nl = isqrt64(nl2 as u64).max(1) as i64;
    // нормаль удару (від точки дотику до центра кулі), довжина 2R
    let nnx = nx * BALL_D as i64 / nl;
    let nny = ny * BALL_D as i64 / nl;
    let gx = tb.x - nnx as i32;
    let gy = tb.y - nny as i32;
    let cue = &game.balls[CUE];
    let dx = (gx - cue.x) as i64;
    let dy = (gy - cue.y) as i64;
    let dl2 = dx * dx + dy * dy;
    if dl2 == 0 {
        return dir;
    }
    let dl = isqrt64(dl2 as u64).max(1) as i64;
    let l1 = isqrt64((dir.0 as i64 * dir.0 as i64 + dir.1 as i64 * dir.1 as i64) as u64).max(1) as i64;
    let dot = dir.0 as i64 * dx + dir.1 as i64 * dy;
    if dot <= 0 {
        return dir;
    }
    // косинус кута у Q16: dot / (l1*dl)
    let cos_q = (dot * 65536) / (l1 * dl).max(1);
    if cos_q > 63000 {
        // ~14°
        (dx as i32, dy as i32)
    } else {
        dir
    }
}

fn on_press(ui: &mut Ui, game: &mut Game, x: i32, y: i32) {
    ui.moved = false;
    ui.touched = true;
    // шухляда (відкрита або відкривається з правого краю; орієнтуємось на перший дотик,
    // бо палець за час антидригу вже встигає зсунутися вліво)
    if ui.drawer_x > 0
        || ui.sx >= SCREEN_W - EDGE_ZONE
        || x >= SCREEN_W - EDGE_ZONE
    {
        ui.drag = DRAG_DRAWER;
        ui.drawer_start = ui.drawer_x;
        ui.drawer_x = ui.drawer_x
            .max((SCREEN_W - ui.sx).clamp(0, DRAWER_W))
            .min(DRAWER_W);
        ui.need_full = true;
        return;
    }
    match game.phase {
        PH_OVER => {
            // нова партія тим самим режимом/суперником
            ui.drag = DRAG_NONE;
            ui.want_save = true;
            let mode = game.mode;
            let cpu = ui.sel_cpu;
            let seed = (game.tick_n ^ (game.shots << 7) ^ 0x9E37_79B9).wrapping_mul(2654435761);
            *game = Game::new(mode, cpu, seed);
            ui.need_full = true;
        }
        PH_BALL_IN_HAND => {
            let cue = &game.balls[CUE];
            let (csx, csy) = ball_screen(cue);
            if (x - csx).abs() <= 14 && (y - csy).abs() <= 14 {
                ui.drag = DRAG_CUE;
            } else {
                let wx = (x - CLOTH_X) * MP;
                let wy = (y - CLOTH_Y) * MP;
                if game.place_cue(wx, wy) {
                    game.confirm_placement();
                }
            }
        }
        PH_AIM => {
            if ui.taptap && ui.aim == 2 {
                // другий тап у режимі TAP-TAP: точка «відпускання»
                let ((dx, dy), power) = shot_from_drag(ui.anchor_x, ui.anchor_y, x, y);
                ui.dir = (dx, dy);
                ui.power = power;
                ui.aim = 1;
                ui.drag = DRAG_AIM;
                return;
            }
            if let Some((num, bsx, bsy)) = nearest_ball(game, x, y) {
                let dx = x - bsx;
                let dy = y - bsy;
                let l2 = dx * dx + dy * dy;
                let (ax, ay) = if l2 == 0 {
                    (bsx, bsy - BALL_R_PX)
                } else {
                    let l = isqrt64(l2 as u64).max(1) as i32;
                    (bsx + dx * BALL_R_PX / l, bsy + dy * BALL_R_PX / l)
                };
                ui.anchor_ball = num;
                ui.anchor_x = ax;
                ui.anchor_y = ay;
                ui.dir = (0, 0);
                ui.power = 0;
                ui.aim = 1;
                ui.drag = DRAG_AIM;
            }
        }
        _ => {}
    }
}

fn on_move(ui: &mut Ui, game: &mut Game, x: i32, y: i32) {
    ui.touched = true;
    match ui.drag {
        DRAG_DRAWER => {
            let dx = ui.sx - x;
            if dx.abs() > 4 {
                ui.moved = true;
            }
            ui.drawer_x = (ui.drawer_start + dx).clamp(0, DRAWER_W);
            // якщо тягнули від краю — drawer_start був 0, але початковий зсув ураховуємо
            ui.need_full = true;
        }
        DRAG_AIM => {
            if (x - ui.sx).abs() > 6 || (y - ui.sy).abs() > 6 {
                ui.moved = true;
            }
            let ((dx, dy), power) = shot_from_drag(ui.anchor_x, ui.anchor_y, x, y);
            ui.dir = (dx, dy);
            ui.power = power;
            ui.aim = 1;
        }
        DRAG_CUE => {
            let wx = (x - CLOTH_X) * MP;
            let wy = (y - CLOTH_Y) * MP;
            let _ = game.place_cue(wx, wy);
        }
        _ => {}
    }
}

fn on_release(ui: &mut Ui, game: &mut Game, x: i32, y: i32) {
    ui.touched = true;
    match ui.drag {
        DRAG_DRAWER => {
            let was_open = ui.drawer_start >= DRAWER_W;
            if !ui.moved {
                if was_open {
                    // тап: перевіряємо кнопки
                    match drawer_hit(Point::new(x, y), ui) {
                        Act::SetMode(i) => ui.sel_mode = i as usize,
                        Act::SetCpu(c) => {
                            ui.sel_cpu = c;
                            if !ui.demo {
                                game.cpu = c;
                            }
                        }
                        Act::ToggleSmart => ui.smart = !ui.smart,
                        Act::ToggleLine => ui.line = !ui.line,
                        Act::ToggleTaptap => {
                            ui.taptap = !ui.taptap;
                            if !ui.taptap {
                                ui.aim = 0;
                            }
                        }
                        Act::NewGame => {
                            ui.want_save = true;
                            let seed = (game.tick_n ^ (game.shots << 7) ^ 0x9E37_79B9)
                                .wrapping_mul(2654435761);
                            *game = Game::new(Mode::from_index(ui.sel_mode), ui.sel_cpu, seed);
                            ui.drawer_x = 0;
                            ui.aim = 0;
                            ui.need_full = true;
                        }
                        Act::ToggleDemo => {
                            ui.demo = !ui.demo;
                            if ui.demo {
                                ui.saved_cpu = game.cpu;
                                game.cpu = 3;
                            } else {
                                game.cpu = ui.saved_cpu;
                            }
                        }
                        Act::Exit => {
                            ui.want_exit = true;
                        }
                        Act::Close => {
                            ui.drawer_x = 0;
                            ui.need_full = true;
                        }
                        Act::None => {}
                    }
                    ui.want_save = true;
                } else if ui.sx >= SCREEN_W - EDGE_ZONE {
                    // тап по язичку/краю теж відкриває шухляду
                    ui.drawer_x = DRAWER_W;
                    ui.need_full = true;
                } else {
                    ui.drawer_x = 0;
                    ui.need_full = true;
                }
            } else {
                ui.drawer_x = if ui.drawer_x > DRAWER_W / 3 { DRAWER_W } else { 0 };
                if ui.drawer_x == 0 {
                    ui.aim = 0;
                }
                ui.need_full = true;
            }
        }
        DRAG_AIM => {
            let mut dir = ui.dir;
            let power = ui.power;
            if ui.smart && ui.anchor_ball != 0 && dir != (0, 0) {
                dir = smart_aim_dir(game, ui.anchor_ball, ui.anchor_x, ui.anchor_y, dir);
            }
            if power >= 5 && dir != (0, 0) {
                let _ = game.shoot(dir.0, dir.1, power);
                ui.aim = 0;
                ui.power = 0;
                ui.dir = (0, 0);
            } else if ui.taptap && !ui.moved {
                // перший тап у TAP-TAP: чекаємо другий
                ui.aim = 2;
            } else {
                ui.aim = 0;
                ui.power = 0;
                ui.dir = (0, 0);
            }
        }
        DRAG_CUE => {
            game.confirm_placement();
        }
        _ => {}
    }
    ui.drag = DRAG_NONE;
    ui.need_full = ui.need_full || (ui.drawer_x > 0);
    let _ = y;
}

// ── Кадр ─────────────────────────────────────────────────────────────────────

struct Renderer {
    prev_ball: [Rect; 16],
    prev_aim: Rect,
    prev_banner: Rect,
    prev_over: Rect,
    prev_hint: Rect,
    prev_tray: u16,
    hud_key: (u8, u32, u32, u8, bool, bool, u8, u32),
    inited: bool,
}

impl Renderer {
    fn new() -> Self {
        Self {
            prev_ball: [Rect::EMPTY; 16],
            prev_aim: Rect::EMPTY,
            prev_banner: Rect::EMPTY,
            prev_over: Rect::EMPTY,
            prev_hint: Rect::EMPTY,
            prev_tray: 0,
            hud_key: (255, u32::MAX, u32::MAX, 255, false, false, 255, u32::MAX),
            inited: false,
        }
    }

    fn snap(&mut self, ui: &Ui, game: &Game) {
        for i in 0..16 {
            self.prev_ball[i] = ball_rect(&game.balls[i]);
        }
        self.prev_aim = aim_rect(ui, game);
        self.prev_banner = if game.banner != BN_NONE && game.banner_ttl > 0 {
            BANNER_RECT
        } else {
            Rect::EMPTY
        };
        self.prev_over = if game.phase == PH_OVER { OVER_RECT } else { Rect::EMPTY };
        self.prev_hint = if game.phase == PH_BALL_IN_HAND || ui.aim == 2 {
            HINT_RECT
        } else {
            Rect::EMPTY
        };
        self.prev_tray = tray_mask(game);
        self.hud_key = hud_key(ui, game);
    }

    fn full(&mut self, hw: &mut Board, ui: &Ui, game: &Game) {
        paint_bg(FULL_RECT);
        draw_scene(ui, game, GAME_AREA);
        draw_hud(ui, game);
        if ui.drawer_x > 0 {
            draw_drawer(ui, game);
        }
        hw.present_all();
        self.snap(ui, game);
        self.inited = true;
    }

    fn draw(&mut self, hw: &mut Board, ui: &Ui, game: &Game) {
        if !self.inited || ui.need_full || ui.drawer_x > 0 {
            self.full(hw, ui, game);
            return;
        }
        let mut d = Dirty::new();
        for i in 0..16 {
            let cur = ball_rect(&game.balls[i]);
            if cur != self.prev_ball[i] {
                d.add(cur.union(self.prev_ball[i]));
                self.prev_ball[i] = cur;
            }
        }
        let aim = aim_rect(ui, game);
        if aim != self.prev_aim {
            d.add(aim.union(self.prev_aim));
            self.prev_aim = aim;
        }
        let ban = if game.banner != BN_NONE && game.banner_ttl > 0 {
            BANNER_RECT
        } else {
            Rect::EMPTY
        };
        if ban != self.prev_banner {
            d.add(ban.union(self.prev_banner));
            self.prev_banner = ban;
        }
        let ov = if game.phase == PH_OVER { OVER_RECT } else { Rect::EMPTY };
        if ov != self.prev_over {
            d.add(ov.union(self.prev_over));
            self.prev_over = ov;
        }
        let hint = if game.phase == PH_BALL_IN_HAND || ui.aim == 2 {
            HINT_RECT
        } else {
            Rect::EMPTY
        };
        if hint != self.prev_hint {
            d.add(hint.union(self.prev_hint));
            self.prev_hint = hint;
        }
        let tm = tray_mask(game);
        if tm != self.prev_tray {
            d.add(TRAY_RECT);
            self.prev_tray = tm;
        }
        let n = d.merge();
        for k in 0..n {
            let rc = d.r[k].clip_to(GAME_AREA);
            if rc.is_empty() {
                continue;
            }
            render_rect(ui, game, rc);
            hw.present_rect(rc.x as u16, rc.y as u16, rc.w as u16, rc.h as u16);
        }
        let key = hud_key(ui, game);
        if key != self.hud_key {
            self.hud_key = key;
            draw_hud(ui, game);
            hw.present_rect(0, 0, SCREEN_W as u16, HUD_H as u16);
        }
    }
}

fn hud_key(ui: &Ui, game: &Game) -> (u8, u32, u32, u8, bool, bool, u8, u32) {
    let (a, b) = game.scores();
    (
        game.turn,
        a,
        b,
        ui.power,
        ui.aim != 0,
        ui.demo,
        game.mode.index() as u8,
        if game.mode == Mode::Practice { game.shots } else { 0 },
    )
}

// ── Тач ──────────────────────────────────────────────────────────────────────

fn poll_touch(hw: &mut Board, ui: &mut Ui, game: &mut Game, now: u32) {
    let mut pressed = false;
    let mut pt = Point::zero();
    if now >= 1200 && hw.touch.pressed() {
        pt = hw.touch.point();
        pressed = hw.touch.pressed();
    }
    if pressed {
        let x = pt.x;
        let y = pt.y;
        if !ui.was_down {
            ui.was_down = true;
            ui.stable = 1;
            ui.sx = x;
            ui.sy = y;
            ui.last_x = x;
            ui.last_y = y;
        } else if ui.stable < 3 {
            if (x - ui.last_x).abs() <= 40 && (y - ui.last_y).abs() <= 40 {
                ui.stable += 1;
            } else {
                ui.stable = 1;
            }
            ui.last_x = x;
            ui.last_y = y;
            if ui.stable == 2 {
                // ui.sx/ui.sy — точка першого дотику, не перезаписуємо її тут
                on_press(ui, game, x, y);
            }
        } else if x != ui.last_x || y != ui.last_y {
            ui.last_x = x;
            ui.last_y = y;
            on_move(ui, game, x, y);
        }
    } else if ui.was_down {
        ui.was_down = false;
        if ui.stable >= 2 {
            on_release(ui, game, ui.last_x, ui.last_y);
        } else {
            ui.drag = DRAG_NONE;
        }
        ui.stable = 0;
    }
}

// ── UART ─────────────────────────────────────────────────────────────────────

fn handle_uart(
    ch: u8,
    game: &mut Game,
    ui: &mut Ui,
    st: &mut u8,
    acc: &mut u32,
    hw: &mut Board,
) -> bool {
    // T<xx><yy> — поставити біток у відсотках сукна
    if *st > 0 {
        if ch.is_ascii_digit() {
            *acc = *acc * 10 + (ch - b'0') as u32;
            *st += 1;
            if *st == 5 {
                let v = *acc;
                let px = (v / 100) as i32;
                let py = (v % 100) as i32;
                let wx = CLOTH_W * px / 100;
                let wy = CLOTH_H * py / 100;
                let ok = game.place_cue(wx, wy);
                println!("BILLIARD: T{} -> ({}%,{}%) ok={}", v, px, py, ok);
                *st = 0;
                *acc = 0;
                return true;
            }
        } else {
            *st = 0;
            *acc = 0;
        }
        return false;
    }
    match ch {
        b'D' | b'd' => {
            ui.demo = !ui.demo;
            if ui.demo {
                ui.saved_cpu = game.cpu;
                game.cpu = 3;
            } else {
                game.cpu = ui.saved_cpu;
            }
            println!("BILLIARD: demo={}", ui.demo);
            true
        }
        b'S' | b's' => {
            println!(
                "BILLIARD: mode={} cpu={} turn={} phase={} phase_num={} shots={} left={} scores=({},{}) streak={}",
                game.mode.name(),
                game.cpu,
                game.turn,
                game.phase,
                game.phase,
                game.shots,
                game.colored_left(),
                game.pl[0].pots,
                game.pl[1].pots,
                game.max_streak
            );
            true
        }
        b'R' | b'r' => {
            let seed = hw.rng.random();
            *game = Game::new(Mode::from_index(ui.sel_mode), ui.sel_cpu, seed);
            ui.aim = 0;
            ui.need_full = true;
            println!("BILLIARD: нова партія");
            true
        }
        b'M' | b'm' => {
            ui.sel_mode = (ui.sel_mode + 1) % Mode::COUNT;
            let seed = hw.rng.random();
            *game = Game::new(Mode::from_index(ui.sel_mode), ui.sel_cpu, seed);
            ui.aim = 0;
            ui.need_full = true;
            println!("BILLIARD: mode={}", game.mode.name());
            true
        }
        b'O' | b'o' => {
            ui.sel_cpu = (ui.sel_cpu + 1) % 4;
            let seed = hw.rng.random();
            *game = Game::new(Mode::from_index(ui.sel_mode), ui.sel_cpu, seed);
            ui.aim = 0;
            ui.need_full = true;
            println!("BILLIARD: cpu={}", ui.sel_cpu);
            true
        }
        b'A' | b'a' => {
            if game.phase == PH_AIM {
                game.ai_take_shot();
                println!("BILLIARD: AI постріл power={}", game.last_power);
            }
            true
        }
        b'B' | b'b' => {
            // розбиття: біток у найближчу кольорову кулю на повну силу
            if game.phase == PH_AIM {
                let cue = game.balls[CUE];
                let mut best = 0usize;
                let mut bd = i64::MAX;
                for i in 1..MAX_BALLS {
                    let b = &game.balls[i];
                    if b.potted {
                        continue;
                    }
                    let dx = (b.x - cue.x) as i64;
                    let dy = (b.y - cue.y) as i64;
                    let d2 = dx * dx + dy * dy;
                    if d2 < bd {
                        bd = d2;
                        best = i;
                    }
                }
                if best != 0 {
                    let b = game.balls[best];
                    let ok = game.shoot(b.x - cue.x, b.y - cue.y, 100);
                    println!("BILLIARD: розбиття ok={}", ok);
                }
            }
            true
        }
        b'P' | b'p' => {
            println!(
                "BILLIARD: aim={} anchor=({},{}) ball={} dir=({},{}) power={} phase={}",
                ui.aim,
                ui.anchor_x,
                ui.anchor_y,
                ui.anchor_ball,
                ui.dir.0,
                ui.dir.1,
                ui.power,
                game.phase
            );
            true
        }
        b'1'..=b'5' => {
            ui.sel_mode = (ch - b'1') as usize;
            let seed = hw.rng.random();
            *game = Game::new(Mode::from_index(ui.sel_mode), ui.sel_cpu, seed);
            ui.aim = 0;
            ui.need_full = true;
            println!("BILLIARD: mode={}", game.mode.name());
            true
        }
        b'T' | b't' => {
            *st = 1;
            *acc = 0;
            false
        }
        _ => false,
    }
}

// ── Точка входу ──────────────────────────────────────────────────────────────

#[esp_hal::main]
fn main() -> ! {
    let mut hw = Board::init();
    let (run, failed) = Game::selftest();
    println!("BILLIARD: selftest {}/{} failed={}", run - failed, run, failed);
    init_sprites();

    let raw = hw.load_best(SAVE_FILE);
    let mut ui = Ui {
        demo: false,
        smart: true,
        line: true,
        taptap: false,
        drawer_x: 0,
        drawer_start: 0,
        sx: 0,
        sy: 0,
        last_x: 0,
        last_y: 0,
        was_down: false,
        stable: 0,
        drag: DRAG_NONE,
        moved: false,
        aim: 0,
        anchor_x: 0,
        anchor_y: 0,
        anchor_ball: 0,
        dir: (0, 0),
        power: 0,
        sel_mode: 0,
        sel_cpu: 2,
        best_streak: 0,
        min_shots: 0,
        need_full: false,
        want_save: false,
        want_exit: false,
        touched: true,
        saved_cpu: 0,
    };
    if raw != 0 {
        ui.best_streak = raw & 0xFFF;
        ui.min_shots = (raw >> 12) & 0xFFF;
        let s = ((raw >> 24) & 0xFF) as u8;
        ui.sel_mode = ((s & 7) as usize).min(Mode::COUNT - 1);
        ui.sel_cpu = (s >> 3) & 3;
        ui.smart = (s >> 5) & 1 != 0;
        ui.line = (s >> 6) & 1 != 0;
        ui.taptap = (s >> 7) & 1 != 0;
        // якщо у файлі лишився старий/нульовий mode — не виходимо за межі
        if ui.sel_cpu > 3 {
            ui.sel_cpu = 2;
        }
    }
    ui.demo = hw.start_in_demo(cfg!(feature = "demo"));
    let mode = Mode::from_index(ui.sel_mode);
    let mut game = Game::new(mode, ui.sel_cpu, hw.rng.random());
    if ui.demo {
        ui.saved_cpu = game.cpu;
        game.cpu = 3;
    }

    let mut rend = Renderer::new();
    let t_base = Instant::now();
    let mut sim_at: u32 = 0;
    let mut last_touch: u32 = 0;
    let mut next_ai_at: u32 = 0;
    let mut over_saved = false;
    let mut over_at: u32 = 0;

    // перший повний кадр
    let t0 = Instant::now();
    ui.need_full = true;
    rend.draw(&mut hw, &ui, &game);
    println!(
        "BILLIARD: старт, повний кадр = {} ms, demo={}, mode={}, cpu={}, best_streak={}",
        elapsed_ms(t0),
        ui.demo,
        game.mode.name(),
        game.cpu,
        ui.best_streak
    );

    let mut uart_st: u8 = 0;
    let mut uart_acc: u32 = 0;

    let mut frame: u32 = 0;
    let mut win_frames: u32 = 0;
    let mut win_ms: u32 = 0;
    let mut t_win = Instant::now();
    let mut last_frame_ms: u32 = 0;
    let mut last_tick: u32 = u32::MAX;

    loop {
        let now = elapsed_ms(t_base);

        // ── UART
        while let Some(ch) = hw.poll_uart_byte() {
            match ch {
                b'X' | b'x' | b'Q' | b'q' => {
                    if game.max_streak > ui.best_streak {
                        ui.best_streak = game.max_streak;
                    }
                    if game.phase == PH_OVER && game.mode == Mode::Practice {
                        if ui.min_shots == 0 || game.shots < ui.min_shots {
                            ui.min_shots = game.shots;
                        }
                    }
                    hw.save_best(SAVE_FILE, ui.save_word());
                    println!(
                        "BILLIARD: вихід у GameLauncher (shots={}, streak={})",
                        game.shots, game.max_streak
                    );
                    hw.exit_to_launcher();
                }
                other => {
                    if handle_uart(other, &mut game, &mut ui, &mut uart_st, &mut uart_acc, &mut hw) {
                        ui.touched = true;
                    }
                }
            }
        }

        // ── Симуляція 60 Гц (на паузі, поки відкрита шухляда меню)
        if ui.drawer_x > 0 {
            sim_at = now;
        } else {
            while now >= sim_at + TICK_MS {
                sim_at += TICK_MS;
                game.tick();
            }
            // ── ШІ / демо
            if (game.phase == PH_AIM && (ui.demo || game.is_cpu())) && now >= next_ai_at {
                game.ai_take_shot();
                next_ai_at = now + if ui.demo { 620 } else { 480 };
            }
            if game.phase == PH_BALL_IN_HAND && (ui.demo || game.is_cpu()) {
                game.confirm_placement();
            }
        }

        // ── Тач (опитування 60 Гц, антидригінг усередині)
        if now.wrapping_sub(last_touch) >= 16 {
            last_touch = now;
            poll_touch(&mut hw, &mut ui, &mut game, now);
        }

        // ── Кінець партії: рекорди + збереження (один раз)
        if game.phase == PH_OVER && !over_saved {
            over_saved = true;
            over_at = now;
            if game.max_streak > ui.best_streak {
                ui.best_streak = game.max_streak;
            }
            if game.mode == Mode::Practice && (ui.min_shots == 0 || game.shots < ui.min_shots) {
                ui.min_shots = game.shots;
            }
            hw.save_best(SAVE_FILE, ui.save_word());
            println!(
                "BILLIARD: партія завершена winner={} mode={} shots={} streak={}",
                game.winner,
                game.mode.name(),
                game.shots,
                game.max_streak
            );
        }
        if ui.demo && game.phase == PH_OVER && over_saved && now >= over_at + 3000 {
            let seed = hw.rng.random();
            game = Game::new(Mode::from_index(ui.sel_mode), 3, seed);
            ui.aim = 0;
            ui.need_full = true;
            println!("BILLIARD: демо — нова партія");
        }

        if game.phase != PH_OVER {
            over_saved = false;
        }

        if ui.want_exit {
            if game.max_streak > ui.best_streak {
                ui.best_streak = game.max_streak;
            }
            if ui.min_shots == 0 && game.mode == Mode::Practice {
                // нічого
            }
            hw.save_best(SAVE_FILE, ui.save_word());
            println!(
                "BILLIARD: вихід у GameLauncher (тач, shots={})",
                game.shots
            );
            hw.exit_to_launcher();
        }

        // ── Кадр (тільки коли щось змінилося)
        if game.tick_n != last_tick || ui.touched || ui.need_full || !rend.inited {
            let t_frame = Instant::now();
            rend.draw(&mut hw, &ui, &game);
            last_frame_ms = elapsed_ms(t_frame);
            last_tick = game.tick_n;
            ui.need_full = false;
            ui.touched = false;
            frame += 12;
            win_frames += 1;
            win_ms += last_frame_ms;
        }
        if frame >= 300 {
            let total = elapsed_ms(t_win);
            let fps = if total > 0 { (win_frames * 1000) / total } else { 0 };
            println!(
                "BILLIARD: tick={} fps={} avg={}ms last={}ms phase={} left={} aim={} power={}",
                game.tick_n,
                fps,
                win_ms / win_frames.max(1),
                last_frame_ms,
                game.phase,
                game.colored_left(),
                ui.aim,
                ui.power
            );
            win_frames = 0;
            win_ms = 0;
            frame = 0;
            t_win = Instant::now();
        }

        if ui.want_save {
            ui.want_save = false;
            if game.max_streak > ui.best_streak {
                ui.best_streak = game.max_streak;
            }
            hw.save_best(SAVE_FILE, ui.save_word());
        }

        hw.delay.delay_millis(2);
    }
}
