//! `BASTION` — класичний tower defense зі звивистим шляхом для NM-CYD-C5 (ESP32-C5).
//!
//! Псевдо-3D: ізометрична карта 9×9 (ромби 32×16 px) із виступом-«скелею»,
//! вежі та вороги — об'ємні призми з трьома градаціями світла, тіні, HP-смуги,
//! снаряди, вибухи, крижані імпульси й блискавки. Уся математика цілочисельна.
//!
//! Керування (один палець):
//! - тап по кнопці вежі знизу — вибрати тип будівництва, тап по клітинці — збудувати;
//! - тап по вежі на карті (або по клітинці) — виділити її: праворуч з'являються
//!   `UP` (прокачка) і `SELL` (продаж 70 %), навколо вежі — коло радіуса;
//! - кнопка `WAVE` — достроково викликати наступну хвилю (бонус золотом);
//! - `DEMO` / `EXIT` — автопілот і вихід у GameLauncher.
//!
//! UART 115200 (перевірка без пальця): `X`/`Q` — вихід, `D` — демо, `S` — статус,
//! `1`..`4` — вибрати тип вежі, `B<col><row>` — збудувати (напр. `B20`), `T<col><row>` —
//! виділити вежу, `U` — прокачати, `R` — продати, `W` — наступна хвиля, `G` — +500 золота,
//! `Z` — додати гобліна, `?` — знімок екрана.

#![no_std]
#![no_main]

use core::fmt::Write;
use cyd_c5_common::{
    Board, SCREEN_H, SCREEN_W, fb_mut,
    ui::{
        ACCENT_GOLD, ACCENT_GREEN, ACCENT_RED, BG_DEEP, BTN_STD_BORDER,
        BtnRect, FontKind, LineBuf, TEXT_MUTED, TEXT_WHITE, blend_fill, draw_demo_btn,
        draw_exit_btn, elapsed_ms, fill, rgb, stroke_rect, text, text_centered, u32_str,
    },
};
use cyd_game_bastion::game::*;
use embedded_graphics::{
    pixelcolor::{Rgb565, RgbColor},
    prelude::Point,
};
use esp_hal::time::Instant;
use esp_println::println;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("BASTION PANIC: {:?}", info);
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!(
    "0.1.0",
    "cyd-game-bastion",
    "00:00:00",
    "2026-12-07",
    "5.5.6",
    64 * 1024,
    0,
    u16::MAX,
    0
);

const SAVE_FILE: &str = "BASTION.SAV";

// ── Розкладка екрана ─────────────────────────────────────────────────────────

const HUD_H: i32 = 22;
const PLAY_Y: i32 = 22;
const PLAY_H: i32 = 180;
const BAR_Y: i32 = PLAY_Y + PLAY_H; // 202
const BAR_H: i32 = SCREEN_H - BAR_Y; // 38

// ізометрія: центр клітинки (col,row) = (ORIGIN_X + (col-row)*16, ORIGIN_Y + (col+row)*8)
const TILE_HW: i32 = 16;
const TILE_HH: i32 = 8;
const ORIGIN_X: i32 = 160;
const ORIGIN_Y: i32 = 52;
const CLIFF_H: i32 = 6;

const BTN_DEMO: BtnRect = BtnRect::new(216, 2, 44, 18);
const BTN_EXIT: BtnRect = BtnRect::new(264, 2, 48, 18);
const BTN_UP: BtnRect = BtnRect::new(220, BAR_Y + 3, 97, 15);
const BTN_SELL: BtnRect = BtnRect::new(220, BAR_Y + 20, 97, 15);
const BTN_WAVE: BtnRect = BtnRect::new(220, BAR_Y + 3, 97, 15);

#[inline]
fn tower_btn(i: usize) -> BtnRect {
    BtnRect::new(3 + i as i32 * 53, BAR_Y + 3, 52, 32)
}

// ── Палітра ──────────────────────────────────────────────────────────────────

const C_BAR: Rgb565 = rgb(20, 26, 40);
const C_BAR_LINE: Rgb565 = rgb(46, 58, 82);
const C_SKY: Rgb565 = rgb(10, 13, 24);
const C_GLOW1: Rgb565 = rgb(18, 24, 42);
const C_GLOW2: Rgb565 = rgb(24, 32, 54);
const C_STAR_A: Rgb565 = rgb(62, 78, 112);
const C_STAR_B: Rgb565 = rgb(120, 88, 72);

const C_GRASS_A: Rgb565 = rgb(40, 86, 76);
const C_GRASS_B: Rgb565 = rgb(35, 77, 69);
const C_GRASS_EDGE_L: Rgb565 = rgb(64, 124, 106);
const C_GRASS_EDGE_D: Rgb565 = rgb(20, 48, 46);
const C_GRASS_DARK: Rgb565 = rgb(26, 64, 58);

const C_PATH_A: Rgb565 = rgb(154, 128, 94);
const C_PATH_B: Rgb565 = rgb(140, 115, 84);
const C_PATH_EDGE: Rgb565 = rgb(196, 170, 126);
const C_PATH_DARK: Rgb565 = rgb(102, 82, 58);

const C_CLIFF_L: Rgb565 = rgb(44, 54, 74);
const C_CLIFF_R: Rgb565 = rgb(26, 32, 48);

const C_SHADOW: Rgb565 = rgb(10, 14, 20);

// вежі
const C_STONE_T: Rgb565 = rgb(132, 146, 164);
const C_STONE_L: Rgb565 = rgb(88, 102, 122);
const C_STONE_R: Rgb565 = rgb(54, 64, 84);
const C_WOOD_T: Rgb565 = rgb(184, 132, 80);
const C_WOOD_L: Rgb565 = rgb(142, 96, 54);
const C_WOOD_R: Rgb565 = rgb(94, 60, 34);
const C_IRON_T: Rgb565 = rgb(110, 120, 136);
const C_IRON_L: Rgb565 = rgb(72, 82, 100);
const C_IRON_R: Rgb565 = rgb(44, 50, 66);
const C_IRON_T2: Rgb565 = rgb(88, 98, 116);
const C_IRON_L2: Rgb565 = rgb(56, 64, 82);
const C_IRON_R2: Rgb565 = rgb(34, 40, 54);
const C_BARREL_L: Rgb565 = rgb(150, 160, 178);
const C_BARREL_D: Rgb565 = rgb(52, 58, 72);
const C_COPPER_T: Rgb565 = rgb(226, 158, 82);
const C_COPPER_L: Rgb565 = rgb(174, 112, 54);
const C_COPPER_R: Rgb565 = rgb(112, 68, 34);
const C_ICE_LIGHT: Rgb565 = rgb(190, 242, 255);
const C_ICE_MID: Rgb565 = rgb(96, 198, 236);
const C_ICE_DARK: Rgb565 = rgb(38, 106, 164);
const C_ARC: Rgb565 = rgb(255, 238, 120);
const C_ARC_GLOW: Rgb565 = rgb(250, 178, 58);
const C_GEM1: Rgb565 = rgb(120, 230, 150);
const C_GEM2: Rgb565 = rgb(120, 210, 250);
const C_GEM3: Rgb565 = rgb(250, 210, 90);
const C_ARROW_TIP: Rgb565 = rgb(180, 244, 170);
const C_ARROW_TRAIL: Rgb565 = rgb(244, 226, 160);
const C_MUZZLE: Rgb565 = rgb(255, 160, 70);
const C_RANGE: Rgb565 = rgb(250, 210, 96);

// вороги
const C_LEG: Rgb565 = rgb(44, 34, 46);
const C_GRUNT_T: Rgb565 = rgb(226, 98, 86);
const C_GRUNT_L: Rgb565 = rgb(170, 54, 60);
const C_GRUNT_R: Rgb565 = rgb(108, 30, 44);
const C_GRUNT_HT: Rgb565 = rgb(154, 194, 124);
const C_GRUNT_HL: Rgb565 = rgb(108, 150, 90);
const C_GRUNT_HR: Rgb565 = rgb(66, 98, 60);
const C_RUN_T: Rgb565 = rgb(250, 210, 82);
const C_RUN_L: Rgb565 = rgb(210, 146, 42);
const C_RUN_R: Rgb565 = rgb(140, 88, 26);
const C_RUN_HT: Rgb565 = rgb(244, 236, 176);
const C_RUN_HL: Rgb565 = rgb(196, 184, 124);
const C_RUN_HR: Rgb565 = rgb(128, 116, 76);
const C_BRUTE_T: Rgb565 = rgb(144, 154, 174);
const C_BRUTE_L: Rgb565 = rgb(94, 104, 128);
const C_BRUTE_R: Rgb565 = rgb(58, 66, 88);
const C_BRUTE_HT: Rgb565 = rgb(106, 94, 108);
const C_BRUTE_HL: Rgb565 = rgb(70, 60, 74);
const C_BRUTE_HR: Rgb565 = rgb(44, 36, 48);
const C_BOSS_T: Rgb565 = rgb(176, 96, 226);
const C_BOSS_L: Rgb565 = rgb(116, 54, 166);
const C_BOSS_R: Rgb565 = rgb(68, 28, 108);
const C_BOSS_HT: Rgb565 = rgb(88, 40, 110);
const C_BOSS_HL: Rgb565 = rgb(58, 24, 76);
const C_BOSS_HR: Rgb565 = rgb(36, 14, 50);
const C_EYE: Rgb565 = rgb(255, 238, 96);

const C_HP_BG: Rgb565 = rgb(22, 26, 34);
const C_HP_G: Rgb565 = rgb(96, 216, 110);
const C_HP_Y: Rgb565 = rgb(238, 196, 72);
const C_HP_R: Rgb565 = rgb(232, 82, 82);

const C_BOOM_HOT: Rgb565 = rgb(255, 214, 110);
const C_BOOM_MID: Rgb565 = rgb(246, 130, 52);
const C_BOOM_RING: Rgb565 = rgb(255, 170, 72);
const C_GOLD: Rgb565 = rgb(252, 208, 64);
const C_GOLD_D: Rgb565 = rgb(196, 148, 32);
const C_GOLD_HI: Rgb565 = rgb(255, 244, 176);
const C_HEART: Rgb565 = rgb(232, 82, 96);
const C_ARC_PORTAL: Rgb565 = rgb(96, 232, 190);
const C_EXIT_PORTAL: Rgb565 = rgb(240, 104, 84);
const C_FROST_DOT: Rgb565 = rgb(210, 246, 255);
const C_WHITE: Rgb565 = rgb(255, 255, 255);

// ── Дрібні математичні хелпери ───────────────────────────────────────────────

#[inline]
fn isqrt32(n: u64) -> i32 {
    isqrt(n) as i32
}

#[inline]
fn iso_milli(xm: i32, ym: i32) -> (i32, i32) {
    (
        ORIGIN_X + ((xm - ym) * TILE_HW) / PM,
        ORIGIN_Y + ((xm + ym) * TILE_HH) / PM,
    )
}

#[inline]
fn iso_tile(col: i32, row: i32) -> (i32, i32) {
    (
        ORIGIN_X + (col - row) * TILE_HW,
        ORIGIN_Y + (col + row) * TILE_HH,
    )
}

/// Горизонтальний пів-радіус еліпса кола світу радіуса `r_milli` в ізометрії.
#[inline]
fn world_rx(r_milli: i32) -> i32 {
    (r_milli * 23) / 1000
}

/// Вертикальний пів-радіус еліпса кола світу радіуса `r_milli` в ізометрії.
#[inline]
fn world_ry(r_milli: i32) -> i32 {
    (r_milli * 11) / 1000
}

fn mix(a: Rgb565, b: Rgb565, num: i32, den: i32) -> Rgb565 {
    let inv = den - num;
    let r = (a.r() as i32 * inv + b.r() as i32 * num) / den;
    let g = (a.g() as i32 * inv + b.g() as i32 * num) / den;
    let bl = (a.b() as i32 * inv + b.b() as i32 * num) / den;
    Rgb565::new(r.clamp(0, 31) as u8, g.clamp(0, 63) as u8, bl.clamp(0, 31) as u8)
}

fn entity_color(c: Rgb565, flash: bool, slow: bool) -> Rgb565 {
    let mut out = c;
    if slow {
        out = mix(out, C_ICE_MID, 38, 100);
    }
    if flash {
        out = mix(out, C_WHITE, 62, 100);
    }
    out
}

#[inline]
fn hash2(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^ (h >> 16)
}

// ── Прямокутники (dirty-rect) ────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    const EMPTY: Self = Self { x: 0, y: 0, w: 0, h: 0 };

    #[inline]
    fn area(&self) -> i32 {
        self.w * self.h
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    #[inline]
    fn intersects(&self, o: Rect) -> bool {
        !self.is_empty()
            && !o.is_empty()
            && self.x < o.x + o.w
            && o.x < self.x + self.w
            && self.y < o.y + o.h
            && o.y < self.y + self.h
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

    /// Кліп до смуги ігрового поля.
    fn clip_play(&self) -> Rect {
        let x0 = self.x.max(0);
        let y0 = self.y.max(PLAY_Y);
        let x1 = (self.x + self.w).min(SCREEN_W);
        let y1 = (self.y + self.h).min(PLAY_Y + PLAY_H);
        if x1 <= x0 || y1 <= y0 {
            return Rect::EMPTY;
        }
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

}

struct Dirty {
    r: [Rect; 96],
    n: usize,
}

impl Dirty {
    fn new() -> Self {
        Self { r: [Rect::EMPTY; 96], n: 0 }
    }

    fn add(&mut self, r: Rect) {
        let r = r.clip_play();
        if r.is_empty() {
            return;
        }
        if self.n < self.r.len() {
            self.r[self.n] = r;
            self.n += 1;
        } else {
            let last = self.n - 1;
            self.r[last] = self.r[last].union(r);
        }
    }

    fn merge(&mut self) -> usize {
        let mut count = self.n;
        let mut i = 0;
        while i < count {
            let mut j = i + 1;
            while j < count {
                if self.r[i].intersects(self.r[j]) {
                    let u = self.r[i].union(self.r[j]);
                    if u.area() * 10 <= (self.r[i].area() + self.r[j].area()) * 14 {
                        self.r[i] = u;
                        self.r[j] = self.r[count - 1];
                        count -= 1;
                        continue;
                    }
                }
                j += 1;
            }
            i += 1;
        }
        count
    }
}

// ── Низькорівневі примітиви з відсіканням прямокутником ─────────────────────

#[inline]
fn put_px_clip(x: i32, y: i32, c: Rgb565, cl: Rect) {
    if x >= cl.x && x < cl.x + cl.w && y >= cl.y && y < cl.y + cl.h {
        fb_mut()[(y as usize) * (SCREEN_W as usize) + x as usize] = c;
    }
}

#[inline]
fn hline(x0: i32, x1: i32, y: i32, c: Rgb565, cl: Rect) {
    if y < cl.y || y >= cl.y + cl.h {
        return;
    }
    let a = x0.max(cl.x);
    let b = x1.min(cl.x + cl.w);
    if b <= a {
        return;
    }
    let fb = fb_mut();
    let row = (y as usize) * (SCREEN_W as usize);
    fb[row + a as usize..row + b as usize].fill(c);
}

fn fill_rect_clip(x: i32, y: i32, w: i32, h: i32, c: Rgb565, cl: Rect) {
    if w <= 0 || h <= 0 {
        return;
    }
    let y0 = y.max(cl.y);
    let y1 = (y + h).min(cl.y + cl.h);
    let x0 = x.max(cl.x);
    let x1 = (x + w).min(cl.x + cl.w);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let fb = fb_mut();
    for yy in y0..y1 {
        let row = (yy as usize) * (SCREEN_W as usize);
        fb[row + x0 as usize..row + x1 as usize].fill(c);
    }
}

fn line(mut x0: i32, mut y0: i32, x1: i32, y1: i32, c: Rgb565, cl: Rect) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        put_px_clip(x0, y0, c, cl);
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

fn thick_line(x0: i32, y0: i32, x1: i32, y1: i32, c: Rgb565, cl: Rect, t: i32) {
    if t <= 1 {
        line(x0, y0, x1, y1, c, cl);
        return;
    }
    let lo = -(t / 2);
    let hi = if t % 2 == 0 { t / 2 - 1 } else { t / 2 };
    let mut o = lo;
    while o <= hi {
        line(x0 + o, y0, x1 + o, y1, c, cl);
        o += 1;
    }
    if t >= 3 {
        line(x0, y0 + 1, x1, y1 + 1, c, cl);
    }
}

fn fill_diamond(cx: i32, cy: i32, hw: i32, hh: i32, c: Rgb565, cl: Rect) {
    if hw <= 0 || hh <= 0 {
        return;
    }
    if cy + hh < cl.y || cy - hh >= cl.y + cl.h {
        return;
    }
    if cx + hw < cl.x || cx - hw >= cl.x + cl.w {
        return;
    }
    for dy in -hh..=hh {
        let y = cy + dy;
        if y < cl.y || y >= cl.y + cl.h {
            continue;
        }
        let ad = if dy < 0 { -dy } else { dy };
        let w = hw * (hh - ad) / hh;
        hline(cx - w, cx + w + 1, y, c, cl);
    }
}

fn fill_ellipse(cx: i32, cy: i32, rx: i32, ry: i32, c: Rgb565, cl: Rect) {
    if rx <= 0 || ry <= 0 {
        return;
    }
    if cy + ry < cl.y || cy - ry >= cl.y + cl.h || cx + rx < cl.x || cx - rx >= cl.x + cl.w {
        return;
    }
    let ry2 = (ry * ry) as u64;
    for dy in -ry..=ry {
        let y = cy + dy;
        if y < cl.y || y >= cl.y + cl.h {
            continue;
        }
        let rest = ry2.saturating_sub((dy * dy) as u64);
        let w = rx * isqrt32(rest) / ry;
        hline(cx - w, cx + w + 1, y, c, cl);
    }
}

fn ellipse_ring(cx: i32, cy: i32, rx: i32, ry: i32, c: Rgb565, cl: Rect) {
    if rx <= 0 || ry <= 0 {
        return;
    }
    if cy + ry < cl.y || cy - ry >= cl.y + cl.h || cx + rx < cl.x || cx - rx >= cl.x + cl.w {
        return;
    }
    let rx2 = (rx * rx) as u64;
    let mut dx = -rx;
    while dx <= rx {
        let rest = rx2.saturating_sub((dx * dx) as u64);
        let y = ry * isqrt32(rest) / rx;
        put_px_clip(cx + dx, cy + y, c, cl);
        if y != 0 {
            put_px_clip(cx + dx, cy - y, c, cl);
        }
        dx += 1;
    }
}

/// Заповнена вертикально-проста фігура: зверху межа від `(xa,ya)` до `(xb,yb)`,
/// кожен стовпець заливається вниз на `h` пікселів.
fn fill_vquad(xa: i32, xb: i32, ya: i32, yb: i32, h: i32, c: Rgb565, cl: Rect) {
    if xb < xa || h <= 0 {
        return;
    }
    let span = (xb - xa).max(1);
    let x_lo = xa.max(cl.x);
    let x_hi = xb.min(cl.x + cl.w - 1);
    if x_hi < x_lo {
        return;
    }
    let fb = fb_mut();
    let mut x = x_lo;
    while x <= x_hi {
        let t = x - xa;
        let y = ya + (yb - ya) * t / span;
        let y0 = y.max(cl.y);
        let y1 = (y + h).min(cl.y + cl.h);
        let col = x as usize;
        for yy in y0..y1 {
            fb[(yy as usize) * (SCREEN_W as usize) + col] = c;
        }
        x += 1;
    }
}

/// Об'ємна ізометрична призма: основа — ромб `(cx, cy)` пів-ширини `hw`, пів-висоти
/// `hh`, висота `h` угору. Видно дві бічні грані + верхню грань.
#[allow(clippy::too_many_arguments)]
fn draw_box(
    cx: i32,
    cy: i32,
    hw: i32,
    hh: i32,
    h: i32,
    top: Rgb565,
    left: Rgb565,
    right: Rgb565,
    cl: Rect,
) {
    if hw <= 0 || hh <= 0 || h <= 0 {
        return;
    }
    // швидка відсічка за габаритом
    if cx + hw < cl.x
        || cx - hw >= cl.x + cl.w
        || cy + hh < cl.y
        || cy - h - hh >= cl.y + cl.h
    {
        return;
    }
    let ty = cy - h;
    // ліва грань (від L_t до B_t вниз на h)
    fill_vquad(cx - hw, cx, ty, ty + hh, h, left, cl);
    // права грань (від B_t до R_t вниз на h)
    fill_vquad(cx, cx + hw, ty + hh, ty, h, right, cl);
    // верхня грань
    fill_diamond(cx, ty, hw, hh, top, cl);
}

// ── Фон і карта ──────────────────────────────────────────────────────────────

fn paint_backdrop(cl: Rect) {
    fill_rect_clip(cl.x, cl.y, cl.w, cl.h, C_SKY, cl);
    fill_ellipse(160, 126, 146, 80, C_GLOW1, cl);
    fill_ellipse(160, 126, 96, 50, C_GLOW2, cl);
    // зорі/іскри у детермінованій сітці
    const CELL: i32 = 20;
    let gx0 = cl.x / CELL - 1;
    let gx1 = (cl.x + cl.w) / CELL + 1;
    let gy0 = cl.y / CELL - 1;
    let gy1 = (cl.y + cl.h) / CELL + 1;
    for gy in gy0..=gy1 {
        for gx in gx0..=gx1 {
            let h = hash2(gx * 3 + 1, gy * 5 + 2);
            if (h & 7) == 0 {
                let x = gx * CELL + ((h >> 3) & 15) as i32;
                let y = gy * CELL + ((h >> 7) & 15) as i32;
                let c = if (h >> 11) & 1 == 0 { C_STAR_A } else { C_STAR_B };
                put_px_clip(x, y, c, cl);
            }
        }
    }
}

fn draw_portal(cx: i32, cy: i32, color: Rgb565, cl: Rect) {
    // кільце на землі
    ellipse_ring(cx, cy + 1, 11, 5, color, cl);
    // вертикальна брама
    ellipse_ring(cx, cy - 8, 7, 11, color, cl);
    fill_ellipse(cx, cy - 8, 5, 8, mix(C_SKY, color, 55, 100), cl);
    fill_ellipse(cx, cy - 8, 2, 4, mix(color, C_WHITE, 55, 100), cl);
}

fn draw_tile(game: &Game, col: i32, row: i32, cl: Rect) {
    let (cx, cy) = iso_tile(col, row);
    if cx + TILE_HW + 1 < cl.x
        || cx - TILE_HW - 1 >= cl.x + cl.w
        || cy + TILE_HH + CLIFF_H + 1 < cl.y
        || cy - TILE_HH - 1 >= cl.y + cl.h
    {
        return;
    }
    let is_path = game.path_tile[(row * GRID + col) as usize];

    // зовнішні грані-скеля по нижніх краях платформи
    if row == GRID - 1 {
        fill_vquad(cx - TILE_HW, cx, cy, cy + TILE_HH, CLIFF_H, C_CLIFF_L, cl);
    }
    if col == GRID - 1 {
        fill_vquad(cx, cx + TILE_HW, cy + TILE_HH, cy, CLIFF_H, C_CLIFF_R, cl);
    }

    let alt = ((col + row) & 1) == 0;
    let base = if is_path {
        if alt { C_PATH_A } else { C_PATH_B }
    } else if alt {
        C_GRASS_A
    } else {
        C_GRASS_B
    };
    fill_diamond(cx, cy, TILE_HW, TILE_HH, base, cl);

    // легка текстура
    let h = hash2(col * 7 + 3, row * 11 + 5);
    if is_path {
        let dx = (h % 9) as i32 - 4;
        let dy = ((h >> 4) % 3) as i32 - 1;
        put_px_clip(cx + dx, cy + dy, C_PATH_DARK, cl);
        if (h >> 8) & 1 == 0 {
            put_px_clip(cx - dx, cy - dy, C_PATH_EDGE, cl);
        }
    } else {
        let dx = (h % 11) as i32 - 5;
        let dy = ((h >> 5) % 3) as i32 - 1;
        put_px_clip(cx + dx, cy + dy, C_GRASS_DARK, cl);
        if (h >> 9) & 1 == 0 {
            put_px_clip(cx + dx + 1, cy + dy, C_GRASS_DARK, cl);
        }
    }

    // ребра ромба (світло зверху-ліворуч, тінь знизу-праворуч)
    if is_path {
        line(cx - TILE_HW, cy, cx, cy - TILE_HH, C_PATH_EDGE, cl);
        line(cx, cy - TILE_HH, cx + TILE_HW, cy, C_PATH_EDGE, cl);
        line(cx - TILE_HW, cy, cx, cy + TILE_HH, C_PATH_DARK, cl);
        line(cx, cy + TILE_HH, cx + TILE_HW, cy, C_PATH_DARK, cl);
    } else {
        line(cx - TILE_HW, cy, cx, cy - TILE_HH, C_GRASS_EDGE_L, cl);
        line(cx, cy - TILE_HH, cx + TILE_HW, cy, C_GRASS_EDGE_L, cl);
        line(cx - TILE_HW, cy, cx, cy + TILE_HH, C_GRASS_EDGE_D, cl);
        line(cx, cy + TILE_HH, cx + TILE_HW, cy, C_GRASS_EDGE_D, cl);
    }

    // брами входу (0,1) і виходу (8,8)
    if is_path && col == 0 && row == 1 {
        draw_portal(cx, cy, C_ARC_PORTAL, cl);
    } else if is_path && col == GRID - 1 && row == GRID - 1 {
        draw_portal(cx, cy, C_EXIT_PORTAL, cl);
    }
}

// ── Вежі ─────────────────────────────────────────────────────────────────────

fn aim_dir(px: i32, py: i32, t: &Tower, cx: i32, cy: i32) -> (i32, i32) {
    let (ax, ay) = if t.aim_set {
        iso_milli(t.aim_x, t.aim_y)
    } else {
        (cx - 12, cy + 6)
    };
    let dx = ax - px;
    let dy = ay - py;
    let len = isqrt((dx * dx + dy * dy) as u64) as i32;
    if len <= 0 {
        (-100, 0)
    } else {
        (dx * 100 / len, dy * 100 / len)
    }
}

fn draw_tower(t: &Tower, cl: Rect) {
    let (cx, cy) = iso_tile(t.col as i32, t.row as i32);
    let lvl = t.level;
    let flash = t.flash > 0;

    // тінь на землі
    fill_ellipse(cx, cy + 2, 11, 5, C_SHADOW, cl);

    match t.kind {
        T_ARROW => {
            draw_box(cx, cy, 10, 5, 5, C_STONE_T, C_STONE_L, C_STONE_R, cl);
            let base_top = cy - 5;
            let body_h = 8 + (lvl as i32 - 1) * 2;
            draw_box(
                cx,
                base_top,
                7,
                4,
                body_h,
                C_WOOD_T,
                C_WOOD_L,
                C_WOOD_R,
                cl,
            );
            let roof_y = base_top - body_h;
            let px = cx;
            let py = roof_y - 2;
            let (ux, uy) = aim_dir(px, py, t, cx, cy);
            let blen = 9 + lvl as i32 * 2;
            let ex = px + ux * blen / 100;
            let ey = py + uy * blen / 100;
            thick_line(px, py, ex, ey, C_WOOD_L, cl, 3);
            line(px, py, ex, ey, C_ARROW_TIP, cl);
            put_px_clip(ex, ey, C_WHITE, cl);
            put_px_clip(ex + if ux > 50 { 1 } else { 0 }, ey + if uy > 50 { 1 } else { 0 }, C_WHITE, cl);
            // самоцвіт рівня
            let gem = match lvl {
                1 => C_GEM1,
                2 => C_GEM2,
                _ => C_GEM3,
            };
            fill_diamond(cx, roof_y, 2, 2, gem, cl);
        }
        T_CANNON => {
            draw_box(cx, cy, 10, 5, 6, C_IRON_T, C_IRON_L, C_IRON_R, cl);
            let base_top = cy - 6;
            draw_box(cx, base_top, 6, 3, 5, C_IRON_T2, C_IRON_L2, C_IRON_R2, cl);
            let py = base_top - 6;
            let px = cx;
            let (ux, uy) = aim_dir(px, py, t, cx, cy);
            let recoil = if flash { 2 } else { 0 };
            let bx = px - ux * recoil / 100;
            let by = py - uy * recoil / 100;
            let blen = 12 + lvl as i32 * 2;
            let ex = bx + ux * blen / 100;
            let ey = by + uy * blen / 100;
            thick_line(bx, by, ex, ey, C_BARREL_D, cl, 5);
            thick_line(bx, by, ex, ey, C_BARREL_L, cl, 2);
            fill_ellipse(ex, ey, 2, 2, if flash { C_MUZZLE } else { C_BARREL_D }, cl);
            if flash {
                fill_ellipse(ex, ey, 1, 1, C_WHITE, cl);
            }
        }
        T_FROST => {
            draw_box(cx, cy, 9, 4, 4, C_STONE_T, C_STONE_L, C_STONE_R, cl);
            let top = cy - 4;
            let h = 12 + lvl as i32 * 3;
            let ccy = top - h / 2 - 1;
            fill_diamond(cx, ccy, 4, h / 2, C_ICE_DARK, cl);
            fill_diamond(
                cx,
                ccy - 1,
                2,
                (h / 2 - 2).max(2),
                if flash { C_ICE_LIGHT } else { C_ICE_MID },
                cl,
            );
            put_px_clip(cx - 1, ccy - 2, C_ICE_LIGHT, cl);
            if lvl >= 2 {
                fill_diamond(cx - 5, top - 4, 2, 4, C_ICE_MID, cl);
                fill_diamond(cx + 5, top - 5, 2, 5, C_ICE_DARK, cl);
            }
            if lvl >= 3 {
                fill_diamond(cx - 3, top - 11, 2, 5, C_ICE_LIGHT, cl);
                fill_diamond(cx + 3, top - 10, 2, 4, C_ICE_MID, cl);
            }
            if flash {
                ellipse_ring(cx, ccy, 8, h / 2 + 3, C_ICE_LIGHT, cl);
            }
        }
        T_TESLA => {
            draw_box(cx, cy, 10, 5, 5, C_IRON_T, C_IRON_L, C_IRON_R, cl);
            let top = cy - 5;
            let col_h = 8 + lvl as i32 * 2;
            draw_box(cx, top, 4, 2, col_h, C_COPPER_T, C_COPPER_L, C_COPPER_R, cl);
            let oy = top - col_h - 4;
            let orb_r = 3 + lvl as i32;
            fill_ellipse(cx, oy, orb_r, orb_r, C_ARC_GLOW, cl);
            fill_ellipse(cx, oy, orb_r - 1, orb_r - 1, C_ARC, cl);
            fill_ellipse(cx - 1, oy - 1, 1, 1, C_WHITE, cl);
            if flash {
                ellipse_ring(cx, oy, orb_r + 3, orb_r + 3, C_ARC_GLOW, cl);
            }
        }
        _ => {}
    }
}

// ── Вороги ───────────────────────────────────────────────────────────────────

fn draw_enemy(e: &Enemy, cl: Rect) {
    let (cx, cy) = iso_milli(e.x, e.y);
    let flash = e.flash > 0;
    let slow = e.slow_t > 0;

    // параметри за видом: (тінь rx, ширина тіла, пів-висота ромба, висота тіла, ширина голови, висота голови)
    let (sw, bw, bh, body_h, hw2, hh2, head_h) = match e.kind {
        E_RUNNER => (5, 3, 2, 6, 2, 1, 3),
        E_BRUTE => (10, 7, 3, 10, 4, 2, 4),
        E_BOSS => (13, 10, 5, 13, 5, 3, 5),
        _ => (6, 4, 2, 7, 3, 2, 4),
    };
    // крок: легкий підскок корпуса
    let bob = if ((e.anim >> 2) & 1) == 0 { 0 } else { -1 };
    let step = ((e.anim >> 1) & 1) as i32;

    // тінь
    fill_ellipse(cx, cy + 2, sw, sw / 2, C_SHADOW, cl);

    // ноги (анімація кроку)
    let leg_c = entity_color(C_LEG, flash, slow);
    fill_rect_clip(cx - bw + 1, cy + 1 - step, 2, 3, leg_c, cl);
    fill_rect_clip(cx + 1, cy + 1 - (1 - step), 2, 3, leg_c, cl);

    // кольори виду
    let (bt, bl, br, ht, hl, hr) = match e.kind {
        E_RUNNER => (C_RUN_T, C_RUN_L, C_RUN_R, C_RUN_HT, C_RUN_HL, C_RUN_HR),
        E_BRUTE => (C_BRUTE_T, C_BRUTE_L, C_BRUTE_R, C_BRUTE_HT, C_BRUTE_HL, C_BRUTE_HR),
        E_BOSS => (C_BOSS_T, C_BOSS_L, C_BOSS_R, C_BOSS_HT, C_BOSS_HL, C_BOSS_HR),
        _ => (C_GRUNT_T, C_GRUNT_L, C_GRUNT_R, C_GRUNT_HT, C_GRUNT_HL, C_GRUNT_HR),
    };
    let bt = entity_color(bt, flash, slow);
    let bl = entity_color(bl, flash, slow);
    let br = entity_color(br, flash, slow);
    let ht = entity_color(ht, flash, slow);
    let hl = entity_color(hl, flash, slow);
    let hr = entity_color(hr, flash, slow);

    // плечі громили
    if e.kind == E_BRUTE {
        draw_box(cx - 8, cy + bob, 2, 1, 6, bt, bl, br, cl);
        draw_box(cx + 8, cy + bob, 2, 1, 6, bt, bl, br, cl);
    }

    // тіло
    draw_box(cx, cy + bob, bw, bh, body_h, bt, bl, br, cl);

    // голова
    let head_base = cy + bob - body_h;
    draw_box(cx, head_base, hw2, hh2, head_h, ht, hl, hr, cl);

    // очі (спереду, на нижній частині голови)
    if e.kind == E_BOSS || e.kind == E_BRUTE {
        let eye = if flash { C_WHITE } else { C_EYE };
        let ey = head_base - 1;
        put_px_clip(cx - 2, ey, eye, cl);
        put_px_clip(cx + 2, ey, eye, cl);
    } else if e.kind == E_GRUNT {
        let ey = head_base - 1;
        put_px_clip(cx - 1, ey, rgb(30, 22, 30), cl);
        put_px_clip(cx + 1, ey, rgb(30, 22, 30), cl);
    }

    // роги/корона боса
    if e.kind == E_BOSS {
        let hy = head_base - head_h;
        let horn = if flash { C_WHITE } else { C_GOLD };
        line(cx - hw2, hy + 2, cx - hw2 - 3, hy - 4, horn, cl);
        line(cx + hw2, hy + 2, cx + hw2 + 3, hy - 4, horn, cl);
        put_px_clip(cx - 1, hy, C_GOLD_HI, cl);
        put_px_clip(cx, hy - 1, C_GOLD_HI, cl);
        put_px_clip(cx + 1, hy, C_GOLD_HI, cl);
    }

    // іні/сніжинки на сповільненому
    if slow {
        let t = ((e.anim >> 1) & 7) as i32;
        put_px_clip(cx - sw + 1, cy - 2 + t, C_FROST_DOT, cl);
        put_px_clip(cx + sw - 2, cy - 4 - t, C_FROST_DOT, cl);
    }

    // смужка HP
    if e.hp < e.max_hp || e.kind == E_BRUTE || e.kind == E_BOSS {
        let w = match e.kind {
            E_BOSS => 24,
            E_BRUTE => 18,
            E_RUNNER => 10,
            _ => 12,
        };
        let bx = cx - w / 2;
        let by = head_base - head_h - 8;
        fill_rect_clip(bx - 1, by - 1, w + 2, 4, C_SHADOW, cl);
        fill_rect_clip(bx, by, w, 2, C_HP_BG, cl);
        let frac = ((w as u64) * e.hp as u64 / e.max_hp.max(1) as u64) as i32;
        let col = if e.hp * 2 > e.max_hp {
            C_HP_G
        } else if e.hp * 4 > e.max_hp {
            C_HP_Y
        } else {
            C_HP_R
        };
        fill_rect_clip(bx, by, frac.max(1), 2, col, cl);
    }
}

// ── Снаряди та ефекти ────────────────────────────────────────────────────────

fn draw_proj(p: &Proj, cl: Rect) {
    let (cx, cy) = iso_milli(p.x, p.y);
    match p.kind {
        PROJ_ARROW => {
            let (tx, ty) = iso_milli(p.tx, p.ty);
            let dx = tx - cx;
            let dy = ty - cy;
            let len = isqrt((dx * dx + dy * dy) as u64) as i32;
            let (ux, uy) = if len > 0 {
                (dx * 100 / len, dy * 100 / len)
            } else {
                (0, -100)
            };
            let ex = cx - ux * 7 / 100;
            let ey = cy - uy * 7 / 100;
            line(ex, ey, cx, cy, C_ARROW_TRAIL, cl);
            put_px_clip(cx, cy, C_WHITE, cl);
            put_px_clip(cx - ux / 120, cy - uy / 120, C_ARROW_TIP, cl);
        }
        PROJ_CANNON => {
            fill_ellipse(cx + 1, cy + 2, 3, 2, C_SHADOW, cl);
            fill_ellipse(cx, cy, 3, 3, C_BARREL_D, cl);
            fill_ellipse(cx - 1, cy - 1, 1, 1, C_BARREL_L, cl);
        }
        _ => {}
    }
}

fn draw_arc(x0: i32, y0: i32, x1: i32, y1: i32, seed: u16, cl: Rect) {
    let mut px = x0;
    let mut py = y0;
    let mut k = 1i32;
    while k <= 4 {
        let t = k * 100 / 4;
        let mut nx = x0 + (x1 - x0) * t / 100;
        let mut ny = y0 + (y1 - y0) * t / 100;
        if k < 4 {
            let h = (seed as u32).wrapping_mul(0x9E37_79B1).wrapping_shr((k * 3 + 1) as u32);
            nx += (h % 9) as i32 - 4;
            ny += ((h >> 5) % 7) as i32 - 3;
        }
        line(px + 1, py, nx + 1, ny, C_ARC_GLOW, cl);
        line(px, py, nx, ny, C_ARC, cl);
        px = nx;
        py = ny;
        k += 1;
    }
}

fn draw_fx(f: &Fx, cl: Rect) {
    let (cx, cy) = iso_milli(f.x, f.y);
    let p = (f.ttl_max - f.ttl) as i32;
    let pm = (f.ttl_max as i32).max(1);
    match f.kind {
        FX_BOOM => {
            let max_rx = world_rx(f.radius).max(6);
            let max_ry = world_ry(f.radius).max(3);
            let rx = (max_rx * p / pm).max(2);
            let ry = (max_ry * p / pm).max(1);
            if p * 2 < pm {
                let irx = (max_rx * (p + 1) / pm).max(2);
                let iry = (max_ry * (p + 1) / pm).max(1);
                fill_ellipse(cx, cy, irx, iry, if p * 3 < pm { C_BOOM_HOT } else { C_BOOM_MID }, cl);
            }
            ellipse_ring(cx, cy, rx, ry, C_BOOM_RING, cl);
            // іскри по 8 напрямках
            const DX: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
            const DY: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];
            let mut k = 0usize;
            while k < 8 {
                let sx = cx + DX[k] * rx * 9 / 10;
                let sy = cy + DY[k] * ry * 9 / 10;
                put_px_clip(sx, sy, C_BOOM_HOT, cl);
                put_px_clip(sx + DX[k], sy + DY[k] / 2, C_BOOM_RING, cl);
                k += 1;
            }
        }
        FX_FROST => {
            let max_rx = world_rx(f.radius).max(6);
            let max_ry = world_ry(f.radius).max(3);
            let rx = (max_rx * p / pm).max(2);
            let ry = (max_ry * p / pm).max(1);
            ellipse_ring(cx, cy, rx, ry, C_ICE_LIGHT, cl);
            if rx > 3 {
                ellipse_ring(cx, cy, rx - 2, (ry - 1).max(1), C_ICE_MID, cl);
            }
            let mut k = 0usize;
            while k < 8 {
                let h = hash2(k as i32 * 13 + f.ttl as i32, p + 3);
                let ox = ((h % 15) as i32 - 7) * rx / 10;
                let oy = (((h >> 4) % 7) as i32 - 3) * ry / 8;
                put_px_clip(cx + ox, cy + oy, C_FROST_DOT, cl);
                k += 1;
            }
        }
        FX_SPARK => {
            let r = (pm - p).max(1);
            put_px_clip(cx, cy, C_BOOM_HOT, cl);
            let c = if r <= 2 { C_BOOM_HOT } else { C_BOOM_RING };
            put_px_clip(cx - r, cy, c, cl);
            put_px_clip(cx + r, cy, c, cl);
            put_px_clip(cx, cy - r, c, cl);
            put_px_clip(cx, cy + r, c, cl);
        }
        FX_COIN => {
            let rise = p * 10 / pm;
            let yy = cy - 4 - rise;
            let c = if p * 2 < pm { C_GOLD_HI } else { C_GOLD };
            put_px_clip(cx, yy, c, cl);
            put_px_clip(cx - 1, yy, C_GOLD, cl);
            put_px_clip(cx + 1, yy, C_GOLD, cl);
            put_px_clip(cx, yy - 1, C_GOLD, cl);
            put_px_clip(cx, yy + 1, C_GOLD, cl);
            if p * 3 < pm {
                put_px_clip(cx - 1, yy - 1, C_GOLD_HI, cl);
                put_px_clip(cx + 1, yy + 1, C_GOLD_HI, cl);
            }
        }
        FX_ARC => {
            let (x1, y1) = iso_milli(f.x2, f.y2);
            draw_arc(cx, cy, x1, y1, f.seed, cl);
        }
        FX_MUZZLE => {
            fill_ellipse(cx, cy, 2, 2, C_MUZZLE, cl);
            put_px_clip(cx, cy, C_WHITE, cl);
            put_px_clip(cx - 3, cy, C_MUZZLE, cl);
            put_px_clip(cx + 3, cy, C_MUZZLE, cl);
            put_px_clip(cx, cy - 3, C_MUZZLE, cl);
            put_px_clip(cx, cy + 3, C_MUZZLE, cl);
        }
        _ => {}
    }
}

// ── Габарити для dirty-rect ──────────────────────────────────────────────────

fn enemy_rect(e: &Enemy) -> Rect {
    let (cx, cy) = iso_milli(e.x, e.y);
    let (rx, up) = match e.kind {
        E_BOSS => (18, 42),
        E_BRUTE => (14, 32),
        E_RUNNER => (9, 24),
        _ => (11, 26),
    };
    Rect { x: cx - rx, y: cy - up, w: rx * 2 + 1, h: up + 12 }
}

fn tower_rect_of(t: &Tower) -> Rect {
    let (cx, cy) = iso_tile(t.col as i32, t.row as i32);
    Rect { x: cx - 24, y: cy - 40, w: 49, h: 52 }
}

fn proj_rect(p: &Proj) -> Rect {
    let (cx, cy) = iso_milli(p.x, p.y);
    Rect { x: cx - 9, y: cy - 9, w: 19, h: 19 }
}

fn fx_rect(f: &Fx) -> Rect {
    match f.kind {
        FX_BOOM | FX_FROST => {
            let (cx, cy) = iso_milli(f.x, f.y);
            let rx = world_rx(f.radius) + 5;
            let ry = world_ry(f.radius) + 5;
            Rect { x: cx - rx, y: cy - ry - 4, w: rx * 2 + 1, h: ry * 2 + 9 }
        }
        FX_ARC => {
            let (x0, y0) = iso_milli(f.x, f.y);
            let (x1, y1) = iso_milli(f.x2, f.y2);
            let xa = x0.min(x1) - 8;
            let ya = y0.min(y1) - 8;
            let xb = x0.max(x1) + 8;
            let yb = y0.max(y1) + 8;
            Rect { x: xa, y: ya, w: xb - xa, h: yb - ya }
        }
        FX_COIN => {
            let (cx, cy) = iso_milli(f.x, f.y);
            Rect { x: cx - 8, y: cy - 20, w: 17, h: 28 }
        }
        _ => {
            let (cx, cy) = iso_milli(f.x, f.y);
            Rect { x: cx - 9, y: cy - 9, w: 19, h: 19 }
        }
    }
}

// ── Збірка сцени ─────────────────────────────────────────────────────────────

const ITEM_TOWER: u8 = 0;
const ITEM_ENEMY: u8 = 1;

#[derive(Clone, Copy)]
struct DrawItem {
    depth: i32,
    kind: u8,
    idx: u8,
}

fn collect_items(game: &Game) -> ([DrawItem; MAX_TOWERS + MAX_ENEMIES], usize) {
    let mut arr = [DrawItem { depth: 0, kind: 0, idx: 0 }; MAX_TOWERS + MAX_ENEMIES];
    let mut n = 0usize;
    for i in 0..MAX_TOWERS {
        let t = &game.towers[i];
        if t.alive {
            arr[n] = DrawItem {
                depth: (t.col as i32 + t.row as i32) * PM + 1,
                kind: ITEM_TOWER,
                idx: i as u8,
            };
            n += 1;
        }
    }
    for i in 0..MAX_ENEMIES {
        let e = &game.enemies[i];
        if e.alive {
            arr[n] = DrawItem {
                depth: e.x + e.y + 1,
                kind: ITEM_ENEMY,
                idx: i as u8,
            };
            n += 1;
        }
    }
    // сортування вставками за глибиною (n ≤ 80)
    let mut i = 1usize;
    while i < n {
        let key = arr[i];
        let mut j = i;
        while j > 0 && arr[j - 1].depth > key.depth {
            arr[j] = arr[j - 1];
            j -= 1;
        }
        arr[j] = key;
        i += 1;
    }
    (arr, n)
}

fn draw_item(game: &Game, it: &DrawItem, cl: Rect) {
    if it.kind == ITEM_TOWER {
        let t = &game.towers[it.idx as usize];
        if t.alive && tower_rect_of(t).intersects(cl) {
            draw_tower(t, cl);
        }
    } else {
        let e = &game.enemies[it.idx as usize];
        if e.alive && enemy_rect(e).intersects(cl) {
            draw_enemy(e, cl);
        }
    }
}

fn paint_scene_rect(game: &Game, ui: &Ui, clip: Rect) {
    let cl = clip.clip_play();
    if cl.is_empty() {
        return;
    }
    paint_backdrop(cl);
    let (items, n) = collect_items(game);
    let mut ii = 0usize;
    // глибина 0..16: спершу елементи, чия глибина ≤ глибини поточного шару,
    // потім самі клітинки шару (щоб фронтальні клітинки перекривали задні спрайти)
    let max_d = (GRID - 1) * 2;
    let mut d = 0i32;
    while d <= max_d {
        let td = d * PM;
        while ii < n && items[ii].depth <= td {
            draw_item(game, &items[ii], cl);
            ii += 1;
        }
        let c0 = (d - (GRID - 1)).max(0);
        let c1 = d.min(GRID - 1);
        let mut col = c0;
        while col <= c1 {
            let row = d - col;
            draw_tile(game, col, row, cl);
            col += 1;
        }
        d += 1;
    }
    while ii < n {
        draw_item(game, &items[ii], cl);
        ii += 1;
    }

    for p in game.projs.iter() {
        if p.alive && proj_rect(p).intersects(cl) {
            draw_proj(p, cl);
        }
    }
    for f in game.fx.iter() {
        if f.alive && fx_rect(f).intersects(cl) {
            draw_fx(f, cl);
        }
    }

    // коло радіуса вибраної вежі
    if ui.sel_tower != 255 {
        if let Some(t) = game.towers.get(ui.sel_tower as usize) {
            if t.alive {
                let (cx, cy) = iso_tile(t.col as i32, t.row as i32);
                let r = tower_range(t.kind, t.level);
                let rx = world_rx(r);
                let ry = world_ry(r);
                let bbox = Rect { x: cx - rx, y: cy - ry, w: rx * 2 + 1, h: ry * 2 + 1 };
                if bbox.intersects(cl) {
                    ellipse_ring(cx, cy, rx, ry, C_RANGE, cl);
                    // золоте кільце під вежею
                    ellipse_ring(cx, cy + 1, 11, 5, C_GOLD, cl);
                }
            }
        }
    }
}

// ── HUD ──────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ui {
    sel_kind: u8,
    sel_tower: u8,
    demo: bool,
}

#[inline]
fn disc(cx: i32, cy: i32, r: i32, c: Rgb565) {
    let full = Rect { x: 0, y: 0, w: SCREEN_W, h: SCREEN_H };
    fill_ellipse(cx, cy, r, r, c, full);
}

fn draw_tower_icon(kind: u8, x: i32, y: i32) {
    match kind {
        T_ARROW => {
            fill(x + 1, y + 13, 12, 4, C_STONE_L);
            fill(x + 3, y + 6, 8, 7, C_WOOD_L);
            fill(x + 4, y + 4, 6, 2, C_WOOD_T);
            fill(x + 8, y + 1, 2, 6, C_ARROW_TIP);
            fill(x + 6, y + 3, 2, 1, C_WOOD_T);
        }
        T_CANNON => {
            fill(x + 1, y + 11, 13, 6, C_IRON_L);
            fill(x + 2, y + 12, 11, 2, C_IRON_T);
            fill(x + 4, y + 4, 11, 5, C_BARREL_D);
            fill(x + 5, y + 5, 8, 2, C_BARREL_L);
            fill(x + 13, y + 3, 2, 7, C_BARREL_D);
        }
        T_FROST => {
            fill(x + 1, y + 13, 12, 4, C_STONE_L);
            fill(x + 6, y + 1, 4, 3, C_ICE_LIGHT);
            fill(x + 4, y + 4, 8, 4, C_ICE_MID);
            fill(x + 5, y + 8, 6, 5, C_ICE_DARK);
            fill(x + 7, y + 2, 1, 4, C_WHITE);
        }
        _ => {
            fill(x + 1, y + 13, 12, 4, C_IRON_L);
            fill(x + 5, y + 6, 4, 7, C_COPPER_L);
            fill(x + 5, y + 2, 7, 7, C_ARC_GLOW);
            fill(x + 6, y + 3, 5, 5, C_ARC);
            fill(x + 7, y + 4, 2, 2, C_WHITE);
        }
    }
}

fn draw_heart(x: i32, y: i32, c: Rgb565) {
    fill(x, y, 2, 2, c);
    fill(x + 3, y, 2, 2, c);
    fill(x + 1, y + 2, 4, 2, c);
    fill(x + 2, y + 4, 2, 2, c);
}

fn draw_top_bar(game: &Game, ui: &Ui) {
    fill(0, 0, SCREEN_W as u32, HUD_H as u32, C_BAR);
    fill(0, HUD_H - 1, SCREEN_W as u32, 1, C_BAR_LINE);

    // золото
    disc(10, 11, 5, C_GOLD_D);
    disc(10, 11, 4, C_GOLD);
    disc(9, 10, 1, C_GOLD_HI);
    let mut buf = [0u8; 10];
    text(18, 6, u32_str(game.gold, &mut buf), FontKind::Small, ACCENT_GOLD);

    // життя
    draw_heart(56, 7, C_HEART);
    let mut buf2 = [0u8; 10];
    let lc = if game.lives <= 5 { ACCENT_RED } else { TEXT_WHITE };
    text(66, 6, u32_str(game.lives as u32, &mut buf2), FontKind::Small, lc);

    // хвиля
    let mut l = LineBuf::<16>::new();
    let _ = write!(l, "W{}/{}", game.wave, WAVES);
    text(98, 6, l.as_str(), FontKind::Small, TEXT_WHITE);

    // смужка прогресу: поява ворогів / таймер до хвилі
    let bx = 146i32;
    let bw = 64i32;
    fill(bx, 8, bw as u32, 6, rgb(12, 16, 24));
    let (frac, bar_c) = if game.spawn_left > 0 {
        let total = game.spawn_count.max(1) as u32;
        let done = total.saturating_sub(game.spawn_left as u32);
        (done * 100 / total, ACCENT_RED)
    } else if game.wave < WAVES {
        let dur = if game.wave == 0 {
            FIRST_PREP_TICKS
        } else {
            PREP_TICKS
        } as u32;
        ((dur.saturating_sub(game.next_wave_t as u32)) * 100 / dur.max(1), ACCENT_GREEN)
    } else {
        (100, ACCENT_GOLD)
    };
    let wf = (bw * frac as i32 / 100).clamp(0, bw);
    fill(bx, 8, wf as u32, 6, bar_c);
    stroke_rect(bx, 8, bw as u32, 6, C_BAR_LINE);

    draw_demo_btn(BTN_DEMO, ui.demo, FontKind::Small);
    draw_exit_btn(BTN_EXIT, FontKind::Small);
}

fn draw_bottom_bar(game: &Game, ui: &Ui) {
    fill(0, BAR_Y, SCREEN_W as u32, BAR_H as u32, C_BAR);
    fill(0, BAR_Y, SCREEN_W as u32, 1, C_BAR_LINE);

    for i in 0..TOWER_KINDS {
        let r = tower_btn(i);
        let kind = i as u8;
        let cost = tower_build_cost(kind);
        let can = game.gold >= cost as u32;
        let sel = ui.sel_kind == kind;
        let bg = if sel {
            rgb(58, 74, 108)
        } else if can {
            rgb(30, 38, 54)
        } else {
            rgb(22, 26, 36)
        };
        fill(r.x, r.y, r.w, r.h, bg);
        draw_tower_icon(kind, r.x + 4, r.y + 6);
        let mut buf = [0u8; 10];
        let cs = u32_str(cost as u32, &mut buf);
        let col = if can { ACCENT_GOLD } else { rgb(150, 80, 80) };
        text(r.x + 26, r.y + 13, cs, FontKind::Small, col);
        stroke_rect(
            r.x,
            r.y,
            r.w,
            r.h,
            if sel { ACCENT_GOLD } else { BTN_STD_BORDER },
        );
        if sel {
            fill(r.x + r.w as i32 / 2 - 3, r.y + r.h as i32 - 4, 6, 2, ACCENT_GOLD);
        }
    }

    // права панель: прокачка/продаж вибраної вежі, або кнопка хвилі
    if ui.sel_tower != 255 {
        let idx = ui.sel_tower as usize;
        if idx < MAX_TOWERS && game.towers[idx].alive {
            let uc = game.upgrade_cost(idx);
            if uc > 0 {
                let can = game.gold >= uc as u32;
                let mut l = LineBuf::<16>::new();
                let _ = write!(l, "UP {}G", uc);
                draw_btn(
                    BTN_UP,
                    l.as_str(),
                    FontKind::Small,
                    if can { rgb(36, 86, 62) } else { rgb(28, 34, 46) },
                    if can { TEXT_WHITE } else { TEXT_MUTED },
                    if can { ACCENT_GREEN } else { BTN_STD_BORDER },
                );
            } else {
                draw_btn(
                    BTN_UP,
                    "MAX LEVEL",
                    FontKind::Small,
                    rgb(28, 34, 46),
                    TEXT_MUTED,
                    BTN_STD_BORDER,
                );
            }
            let sv = game.sell_value(idx);
            let mut l2 = LineBuf::<16>::new();
            let _ = write!(l2, "SELL {}G", sv);
            draw_btn(
                BTN_SELL,
                l2.as_str(),
                FontKind::Small,
                rgb(92, 42, 48),
                TEXT_WHITE,
                rgb(190, 84, 92),
            );
            return;
        }
    }

    let can_call = game.can_call_next();
    let mut l = LineBuf::<20>::new();
    if game.spawn_left > 0 {
        let _ = write!(l, "SPAWN {}", game.spawn_left);
    } else if game.wave >= WAVES {
        let _ = write!(l, "FINAL WAVE");
    } else {
        let _ = write!(l, "WAVE +{}G", wave_early_bonus(game.wave));
    }
    draw_btn(
        BTN_WAVE,
        l.as_str(),
        FontKind::Small,
        if can_call && game.wave < WAVES { rgb(36, 86, 62) } else { rgb(26, 32, 44) },
        if can_call && game.wave < WAVES { TEXT_WHITE } else { TEXT_MUTED },
        BTN_STD_BORDER,
    );
    let hint = if ui.sel_kind != 255 {
        "TAP TILE"
    } else {
        "SELECT TOWER"
    };
    text(224, BAR_Y + 23, hint, FontKind::Small, TEXT_MUTED);
}

fn draw_hud(game: &Game, ui: &Ui) {
    draw_top_bar(game, ui);
    draw_bottom_bar(game, ui);
}

fn draw_overlay(game: &Game, best: u32) {
    let win = game.over == OVER_WIN;
    let (c, title) = if win {
        (ACCENT_GREEN, "BASTION HELD")
    } else {
        (ACCENT_RED, "CITADEL FALLEN")
    };
    blend_fill(36, 70, 248, 100, BG_DEEP, 225);
    stroke_rect(36, 70, 248, 100, c);
    text_centered(160, 78, title, FontKind::Bold, c);

    let mut l = LineBuf::<28>::new();
    let _ = write!(l, "SCORE {}", game.score);
    text_centered(160, 102, l.as_str(), FontKind::Small, TEXT_WHITE);

    let mut l2 = LineBuf::<28>::new();
    let _ = write!(l2, "WAVE {}  KILLS {}", game.wave, game.kills);
    text_centered(160, 116, l2.as_str(), FontKind::Small, TEXT_MUTED);

    if best > 0 {
        let mut l3 = LineBuf::<24>::new();
        let _ = write!(l3, "BEST {}", best);
        text_centered(160, 130, l3.as_str(), FontKind::Small, ACCENT_GOLD);
    }
    text_centered(160, 152, "TAP TO PLAY AGAIN", FontKind::Small, TEXT_WHITE);
}

// ── Ввід із тача й UART ──────────────────────────────────────────────────────

fn tile_at_point(p: Point) -> Option<(i32, i32)> {
    for row in 0..GRID {
        for col in 0..GRID {
            let (cx, cy) = iso_tile(col, row);
            let dx = (p.x - cx).abs();
            let dy = (p.y - cy).abs();
            if dx * TILE_HH + dy * TILE_HW <= TILE_HW * TILE_HH {
                return Some((col, row));
            }
        }
    }
    None
}

fn tap_bottom(game: &mut Game, ui: &mut Ui, p: Point) -> bool {
    for i in 0..TOWER_KINDS {
        if tower_btn(i).contains(p) {
            let kind = i as u8;
            ui.sel_kind = if ui.sel_kind == kind { 255 } else { kind };
            ui.sel_tower = 255;
            println!("BASTION: вибрано тип {}", kind);
            return true;
        }
    }
    if ui.sel_tower != 255 {
        let idx = ui.sel_tower as usize;
        if BTN_UP.contains(p) {
            let ok = game.upgrade_tower(idx);
            println!("BASTION: прокачка вежі {} -> {}", idx, ok);
            return true;
        }
        if BTN_SELL.contains(p) {
            let ok = game.sell_tower(idx);
            println!("BASTION: продаж вежі {} -> {}", idx, ok);
            if ok {
                ui.sel_tower = 255;
            }
            return true;
        }
    } else if BTN_WAVE.contains(p) {
        let ok = game.call_next_wave();
        println!("BASTION: виклик хвилі -> {} (wave={})", ok, game.wave);
        return true;
    }
    false
}

fn tap_field(game: &mut Game, ui: &mut Ui, p: Point) -> bool {
    // 1) тап по спрайту вежі (вона вища за свою клітинку)
    let mut hit: Option<usize> = None;
    for (i, t) in game.towers.iter().enumerate() {
        if !t.alive {
            continue;
        }
        let (cx, cy) = iso_tile(t.col as i32, t.row as i32);
        if p.x >= cx - 14 && p.x <= cx + 14 && p.y >= cy - 34 && p.y <= cy + 8 {
            hit = Some(i);
            break;
        }
    }
    if let Some(i) = hit {
        ui.sel_tower = if ui.sel_tower == i as u8 { 255 } else { i as u8 };
        ui.sel_kind = 255;
        return true;
    }
    // 2) клітинка під пальцем
    if let Some((col, row)) = tile_at_point(p) {
        if let Some(i) = game.tower_at_cell(col, row) {
            ui.sel_tower = if ui.sel_tower == i as u8 { 255 } else { i as u8 };
            ui.sel_kind = 255;
            return true;
        }
        if ui.sel_kind != 255 && !ui.demo {
            if game.place_tower(col, row, ui.sel_kind) {
                println!("BASTION: вежа {} у ({},{})", ui.sel_kind, col, row);
                if game.gold < tower_build_cost(ui.sel_kind) as u32 {
                    ui.sel_kind = 255;
                }
                ui.sel_tower = 255;
                return true;
            } else if !game.is_buildable(col, row) {
                println!("BASTION: будувати не можна ({},{})", col, row);
            } else {
                println!("BASTION: не вистачає золота ({},{})", col, row);
            }
            return false;
        }
    }
    if ui.sel_tower != 255 {
        ui.sel_tower = 255;
        return true;
    }
    false
}

fn handle_uart(
    game: &mut Game,
    ui: &mut Ui,
    ch: u8,
    cmd: &mut u8,
    state: &mut u8,
    col: &mut u8,
) -> bool {
    if *state == 1 {
        if ch.is_ascii_digit() {
            *col = ch - b'0';
            *state = 2;
            return false;
        }
        *state = 0;
    } else if *state == 2 {
        *state = 0;
        if ch.is_ascii_digit() {
            let c = *col as i32;
            let r = (ch - b'0') as i32;
            if *cmd == 1 {
                if ui.sel_kind == 255 {
                    ui.sel_kind = T_ARROW;
                }
                let ok = game.place_tower(c, r, ui.sel_kind);
                println!("BASTION: будівництво {},{}/{} -> {}", c, r, ui.sel_kind, ok);
                return true;
            } else if *cmd == 2 {
                if let Some(i) = game.tower_at_cell(c, r) {
                    ui.sel_tower = i as u8;
                    ui.sel_kind = 255;
                    println!("BASTION: вибрано вежу {} у ({},{})", i, c, r);
                    return true;
                } else {
                    println!("BASTION: вежі у ({},{}) немає", c, r);
                }
            }
        }
        *cmd = 0;
        return false;
    }

    match ch {
        b'B' | b'b' => {
            *cmd = 1;
            *state = 1;
        }
        b'T' | b't' => {
            *cmd = 2;
            *state = 1;
        }
        b'1'..=b'4' => {
            let kind = ch - b'1';
            ui.sel_kind = if ui.sel_kind == kind { 255 } else { kind };
            ui.sel_tower = 255;
            println!("BASTION: тип вежі {}", kind);
            return true;
        }
        b'U' | b'u' => {
            if ui.sel_tower != 255 {
                let idx = ui.sel_tower as usize;
                let ok = game.upgrade_tower(idx);
                println!("BASTION: прокачка {} -> {}", idx, ok);
                return true;
            }
        }
        b'R' | b'r' => {
            if ui.sel_tower != 255 {
                let idx = ui.sel_tower as usize;
                let ok = game.sell_tower(idx);
                println!("BASTION: продаж {} -> {}", idx, ok);
                if ok {
                    ui.sel_tower = 255;
                }
                return true;
            }
        }
        b'W' | b'w' => {
            let ok = game.call_next_wave();
            println!("BASTION: виклик хвилі -> {} (wave={})", ok, game.wave);
            return true;
        }
        b'G' | b'g' => {
            game.gold = game.gold.saturating_add(500);
            println!("BASTION: gold={}", game.gold);
            return true;
        }
        b'Z' | b'z' => {
            let ok = game.spawn_enemy(E_GRUNT);
            println!("BASTION: гоблін -> {}", ok);
        }
        b'S' | b's' => {
            println!(
                "BASTION: t={}s gold={} lives={} wave={}/{} next_t={} enemies={} towers={} kills={} score={} over={}",
                game.tick_n / TICKS_PER_SEC,
                game.gold,
                game.lives,
                game.wave,
                WAVES,
                game.next_wave_t,
                game.alive_enemies(),
                game.towers_alive(),
                game.kills,
                game.score,
                game.over
            );
        }
        _ => {}
    }
    false
}

// ── Знімок стану для dirty-rect ──────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
struct TowerSnap {
    alive: bool,
    kind: u8,
    level: u8,
    aim_x: i32,
    aim_y: i32,
    aim_set: bool,
    flash: u8,
}

impl TowerSnap {
    const EMPTY: Self = Self {
        alive: false,
        kind: 0,
        level: 0,
        aim_x: 0,
        aim_y: 0,
        aim_set: false,
        flash: 0,
    };

    fn of(t: &Tower) -> Self {
        Self {
            alive: t.alive,
            kind: t.kind,
            level: t.level,
            aim_x: t.aim_x,
            aim_y: t.aim_y,
            aim_set: t.aim_set,
            flash: t.flash,
        }
    }
}

struct PrevState {
    e: [Rect; MAX_ENEMIES],
    p: [Rect; MAX_PROJS],
    f: [Rect; MAX_FX],
    t: [Rect; MAX_TOWERS],
    ts: [TowerSnap; MAX_TOWERS],
}

impl PrevState {
    fn new() -> Self {
        Self {
            e: [Rect::EMPTY; MAX_ENEMIES],
            p: [Rect::EMPTY; MAX_PROJS],
            f: [Rect::EMPTY; MAX_FX],
            t: [Rect::EMPTY; MAX_TOWERS],
            ts: [TowerSnap::EMPTY; MAX_TOWERS],
        }
    }

    fn clear(&mut self) {
        *self = Self::new();
    }

    /// Запам'ятати поточний стан (після повного перемалювання).
    fn snapshot(&mut self, game: &Game) {
        for i in 0..MAX_ENEMIES {
            self.e[i] = if game.enemies[i].alive {
                enemy_rect(&game.enemies[i])
            } else {
                Rect::EMPTY
            };
        }
        for i in 0..MAX_PROJS {
            self.p[i] = if game.projs[i].alive {
                proj_rect(&game.projs[i])
            } else {
                Rect::EMPTY
            };
        }
        for i in 0..MAX_FX {
            self.f[i] = if game.fx[i].alive {
                fx_rect(&game.fx[i])
            } else {
                Rect::EMPTY
            };
        }
        for i in 0..MAX_TOWERS {
            let t = &game.towers[i];
            self.ts[i] = TowerSnap::of(t);
            self.t[i] = if t.alive { tower_rect_of(t) } else { Rect::EMPTY };
        }
    }

    /// Зібрати dirty-прямокутники змін і оновити знімок.
    fn collect(&mut self, game: &Game, dirty: &mut Dirty) {
        for i in 0..MAX_ENEMIES {
            let r = if game.enemies[i].alive {
                enemy_rect(&game.enemies[i])
            } else {
                Rect::EMPTY
            };
            if r != self.e[i] {
                dirty.add(r.union(self.e[i]));
                self.e[i] = r;
            }
        }
        for i in 0..MAX_PROJS {
            let r = if game.projs[i].alive {
                proj_rect(&game.projs[i])
            } else {
                Rect::EMPTY
            };
            if r != self.p[i] {
                dirty.add(r.union(self.p[i]));
                self.p[i] = r;
            }
        }
        for i in 0..MAX_FX {
            let r = if game.fx[i].alive {
                fx_rect(&game.fx[i])
            } else {
                Rect::EMPTY
            };
            if r != self.f[i] {
                dirty.add(r.union(self.f[i]));
                self.f[i] = r;
            }
        }
        for i in 0..MAX_TOWERS {
            let t = &game.towers[i];
            let snap = TowerSnap::of(t);
            let r = if t.alive { tower_rect_of(t) } else { Rect::EMPTY };
            if snap != self.ts[i] || r != self.t[i] {
                dirty.add(r.union(self.t[i]));
                self.ts[i] = snap;
                self.t[i] = r;
            }
        }
    }
}

// ── Точка входу ──────────────────────────────────────────────────────────────

#[esp_hal::main]
fn main() -> ! {
    let mut hw = Board::init();
    let (run, failed) = Game::selftest();
    println!("BASTION: selftest {}/{} failed={}", run - failed, run, failed);

    let mut ui = Ui { sel_kind: 255, sel_tower: 255, demo: hw.start_in_demo(cfg!(feature = "demo")) };
    let mut game = Game::new(hw.rng.random());
    let mut best = hw.load_best(SAVE_FILE);

    let full_play = Rect { x: 0, y: PLAY_Y, w: SCREEN_W, h: PLAY_H };

    let t0 = Instant::now();
    paint_scene_rect(&game, &ui, full_play);
    draw_hud(&game, &ui);
    hw.present_all();
    println!(
        "BASTION: старт, повний кадр = {} ms, demo={}, best={}",
        elapsed_ms(t0),
        ui.demo,
        best
    );

    let mut prev = PrevState::new();
    prev.snapshot(&game);

    let mut hud_key: (u32, u16, u16, u16, u8, u8, bool, u16) =
        (u32::MAX, 0, 0, 0, 255, 255, false, 0);
    let mut ui_dirty = false;
    let mut full_repaint = false;
    let mut over_drawn = false;
    let mut over_ms: u32 = 0;

    let t_base = Instant::now();
    let mut sim_at: u32 = 0;
    let mut last_touch: u32 = 0;
    let mut last_hud: u32 = 0;
    let mut rendered_tick: u32 = u32::MAX;

    let mut was_pressed = false;
    let mut press_cand = Point::zero();
    let mut press_count: u8 = 0;

    let mut uart_cmd: u8 = 0;
    let mut uart_state: u8 = 0;
    let mut uart_col: u8 = 0;

    let mut frame: u32 = 0;
    let mut win_frames: u32 = 0;
    let mut win_ms: u32 = 0;
    let mut win_rects: u32 = 0;
    let mut t_win = Instant::now();

    loop {
        let now = elapsed_ms(t_base);

        // ── UART
        while let Some(ch) = hw.poll_uart_byte() {
            match ch {
                b'X' | b'x' | b'Q' | b'q' => {
                    if game.score > best {
                        best = game.score;
                        hw.save_best(SAVE_FILE, best);
                    }
                    println!("BASTION: вихід у GameLauncher (score={})", game.score);
                    hw.exit_to_launcher();
                }
                b'D' | b'd' => {
                    ui.demo = !ui.demo;
                    println!("BASTION: demo={}", ui.demo);
                    ui_dirty = true;
                    full_repaint = true;
                }
                other => {
                    if handle_uart(&mut game, &mut ui, other, &mut uart_cmd, &mut uart_state, &mut uart_col) {
                        ui_dirty = true;
                        full_repaint = true;
                    }
                }
            }
        }

        // ── Симуляція 20 Гц
        while now >= sim_at + TICK_MS {
            sim_at += TICK_MS;
            game.tick();
            if ui.demo && game.tick_n % 4 == 0 {
                game.ai_step();
            }
        }

        // ── Тач (опитування 60 Гц)
        if now.wrapping_sub(last_touch) >= 16 {
            last_touch = now;
            let mut pressed = false;
            let mut pt = Point::zero();
            // перші 1.2 с після старту тач не читаємо: XPT2046 інколи дає хибні Z-сплески
            // одразу після ініціалізації дисплея/шини
            if now >= 1200 && hw.touch.pressed() {
                pt = hw.touch.point();
                // подвійна перевірка: після читання координат Z має лишитись натиснутим
                pressed = hw.touch.pressed();
            }
            // антидригінг: тап зараховується лише після ≥3 стабільних опитувань (≥48 мс)
            // і в межах 8 px — одиничні хибні спрацьовування XPT2046 ігноруються
            if pressed {
                if !was_pressed {
                    was_pressed = true;
                    press_count = 1;
                    press_cand = pt;
                } else if press_count < 4 {
                    if (pt.x - press_cand.x).abs() <= 8 && (pt.y - press_cand.y).abs() <= 8 {
                        press_count += 1;
                        press_cand = pt;
                    } else {
                        press_cand = pt;
                        press_count = 1;
                    }
                }
            } else if was_pressed {
                was_pressed = false;
                let p = press_cand;
                let valid = press_count >= 3;
                press_count = 0;
                if valid {
                    if BTN_EXIT.contains(p) {
                        if game.score > best {
                            best = game.score;
                            hw.save_best(SAVE_FILE, best);
                        }
                        println!("BASTION: вихід у GameLauncher (тач)");
                        hw.exit_to_launcher();
                    } else if BTN_DEMO.contains(p) {
                        ui.demo = !ui.demo;
                        ui_dirty = true;
                        full_repaint = true;
                        println!("BASTION: demo={}", ui.demo);
                    } else if game.over != OVER_NONE {
                        game = Game::new(hw.rng.random());
                        ui.sel_kind = 255;
                        ui.sel_tower = 255;
                        over_drawn = false;
                        ui_dirty = true;
                        full_repaint = true;
                        sim_at = now;
                        prev.clear();
                        println!("BASTION: нова партія");
                    } else if p.y >= BAR_Y {
                        if tap_bottom(&mut game, &mut ui, p) {
                            ui_dirty = true;
                            full_repaint = true;
                        }
                    } else if p.y >= PLAY_Y && p.y < PLAY_Y + PLAY_H {
                        if tap_field(&mut game, &mut ui, p) {
                            ui_dirty = true;
                            full_repaint = true;
                        }
                    }
                }
            }
        }

        // ── Кінець партії
        if game.over != OVER_NONE {
            if !over_drawn {
                over_drawn = true;
                over_ms = now;
                paint_scene_rect(&game, &ui, full_play);
                draw_hud(&game, &ui);
                draw_overlay(&game, best);
                hw.present_all();
                if game.score > best {
                    best = game.score;
                    hw.save_best(SAVE_FILE, best);
                }
                println!(
                    "BASTION: партія завершена over={} wave={} kills={} score={} best={}",
                    game.over, game.wave, game.kills, game.score, best
                );
            } else if ui.demo && now.wrapping_sub(over_ms) > 3000 {
                game = Game::new(hw.rng.random());
                ui.sel_kind = 255;
                ui.sel_tower = 255;
                over_drawn = false;
                ui_dirty = true;
                full_repaint = true;
                sim_at = now;
                prev.clear();
                paint_scene_rect(&game, &ui, full_play);
                draw_hud(&game, &ui);
                hw.present_all();
                println!("BASTION: демо — нова партія");
            }
            hw.delay.delay_millis(20);
            continue;
        }

        // ── HUD (не частіше 10 Гц, або одразу після зміни UI)
        let key = (
            game.gold,
            game.lives,
            game.wave,
            game.next_wave_t / 10,
            ui.sel_kind,
            ui.sel_tower,
            ui.demo,
            game.spawn_left,
        );
        if ui_dirty || (key != hud_key && now.wrapping_sub(last_hud) >= 100) {
            hud_key = key;
            last_hud = now;
            ui_dirty = false;
            draw_hud(&game, &ui);
            hw.present_rect(0, 0, SCREEN_W as u16, HUD_H as u16);
            hw.present_rect(0, BAR_Y as u16, SCREEN_W as u16, BAR_H as u16);
        }

        // ── Кадр ігрового поля
        if rendered_tick != game.tick_n || full_repaint {
            rendered_tick = game.tick_n;
            let t_frame = Instant::now();
            if full_repaint {
                full_repaint = false;
                paint_scene_rect(&game, &ui, full_play);
                hw.present_rect(0, PLAY_Y as u16, SCREEN_W as u16, PLAY_H as u16);
                prev.snapshot(&game);
                let frame_ms = elapsed_ms(t_frame);
                frame += 1;
                win_frames += 1;
                win_ms += frame_ms;
                win_rects += 1;
            } else {
                let mut dirty = Dirty::new();
                prev.collect(&game, &mut dirty);
                let n = dirty.merge();
                // якщо змін надто багато — дешевше перемалювати все поле
                let mut total_area = 0i32;
                for k in 0..n {
                    total_area += dirty.r[k].area();
                }
                if total_area * 3 > (SCREEN_W * PLAY_H) * 2 {
                    paint_scene_rect(&game, &ui, full_play);
                    hw.present_rect(0, PLAY_Y as u16, SCREEN_W as u16, PLAY_H as u16);
                    prev.snapshot(&game);
                } else {
                    for k in 0..n {
                        paint_scene_rect(&game, &ui, dirty.r[k]);
                    }
                    for k in 0..n {
                        let r = dirty.r[k];
                        hw.present_rect(r.x as u16, r.y as u16, r.w as u16, r.h as u16);
                    }
                }
                let frame_ms = elapsed_ms(t_frame);
                frame += 1;
                win_frames += 1;
                win_ms += frame_ms;
                win_rects += n as u32;
            }
            if frame % 120 == 0 {
                let total = elapsed_ms(t_win);
                let fps = if total > 0 {
                    (win_frames * 1000) / total
                } else {
                    0
                };
                println!(
                    "BASTION: fps={} frame={}ms avg={}ms rects={} enemies={} gold={} wave={}",
                    fps,
                    elapsed_ms(t_frame),
                    win_ms / win_frames.max(1),
                    win_rects / win_frames.max(1),
                    game.alive_enemies(),
                    game.gold,
                    game.wave
                );
                win_frames = 0;
                win_ms = 0;
                win_rects = 0;
                t_win = Instant::now();
            }
        }

        hw.delay.delay_millis(2);
    }
}

// ── Локальні хелпери, що дублюють ui (щоб не тягнути зайвих імпортів) ────────

fn draw_btn(r: BtnRect, label: &str, kind: FontKind, bg: Rgb565, fg: Rgb565, border: Rgb565) {
    cyd_c5_common::ui::draw_btn(r, label, kind, bg, fg, border);
}
