//! `HEROES` — покрокові мікробаталії в дусі HoMM III для NM-CYD-C5 (ESP32-C5).
//!
//! Поле 16×11 клітинок (світ 512×352, вікно камери 320×168), до 6 юнітів на сторону,
//! черговість за швидкістю, рух → атака, відплата, стрільці з лінією зору, заклинання героя.
//! Правила, баланс, ШІ та 12 рівнів кампанії — у `game.rs` (перевіряються на хості).
//! Графіка — аніме cel-shading спрайти з `sprites.rs` (генеруються `tools/gen_heroes_sprites.py`).
//!
//! Керування (один палець):
//! - тап по юніту → тап по підсвіченій клітинці = рух; тап по ворогу в досяжності → preview
//!   (шкода/відплата) → `CONFIRM`; `WAIT`/`DEFEND`/`CAST`/`END` — у нижній панелі;
//! - тягнути поле — камера (міні-карта в меню);
//! - меню сховане: язичок 6×56 на правому краю, свайп від краю вліво витягує шухляду
//!   (режим, суперник, рівень, камера, cut-in, швидкість ШІ, міні-карта, старт, DEMO, EXIT).
//!
//! UART 115200: `X`/`Q` — вихід, `D` — DEMO, `S` — статус, `N`/`P` — рівень +/-, `R` — рестарт,
//! `0` — автохід гравця (ШІ HARD), `E` — кінець ходу, `W` — чекати, `F` — тримати оборону,
//! `C` — наступне доступне заклинання, `A` — атака першої досяжної цілі, `K` — убити всіх
//! ворогів (тест перемоги), `?` — знімок екрана.

#![no_std]
#![no_main]
#![allow(dead_code)]

use core::fmt::Write;
use cyd_c5_common::{
    Board, SCREEN_H, SCREEN_W, fb_mut,
    ui::{
        ACCENT_CYAN, ACCENT_GOLD, ACCENT_GREEN, ACCENT_RED, BTN_STD_BG, BTN_STD_BORDER, CARD_BG,
        CARD_SEL_BG, FontKind, LineBuf, PANEL_BG, TEXT_MUTED, TEXT_WHITE, BtnRect, blend_fill,
        blend_rgb565, draw_btn, elapsed_ms, fill, rgb, stroke_rect, text, text_centered,
    },
};
use cyd_game_heroes::game::*;
use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::Point,
};
use esp_hal::time::Instant;
use esp_println::println;

#[path = "../sprites.rs"]
mod sprites;
use sprites::*;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("HEROES PANIC: {:?}", info);
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!(
    "0.1.0",
    "cyd-game-heroes",
    "00:00:00",
    "2026-12-16",
    "5.5.6",
    64 * 1024,
    0,
    u16::MAX,
    0
);

const SAVE_FILE: &str = "HEROES.SAV";

// ── Розкладка екрана ─────────────────────────────────────────────────────────

const HUD_H: i32 = 22;
const FIELD_Y: i32 = HUD_H;
const FIELD_H: i32 = 168;
const BAR_Y: i32 = FIELD_Y + FIELD_H; // 190
const BAR_H: i32 = SCREEN_H - BAR_Y; // 50
const HANDLE_W: i32 = 10;
const HANDLE_X: i32 = SCREEN_W - HANDLE_W; // 310
/// Зона біля правого краю, з якої починається свайп/тап шухляди (мертва зона тача ~10–20 px,
/// як у BILLIARD після фіксу).
const EDGE_ZONE: i32 = 24;
const HANDLE_Y: i32 = (SCREEN_H - 56) / 2;
const HANDLE_H: i32 = 56;
const DRAWER_W: i32 = 240;
const DRAWER_X0: i32 = SCREEN_W - DRAWER_W; // 80
const CAM_MAX_X: i32 = WORLD_W - SCREEN_W; // 192
const CAM_MAX_Y: i32 = WORLD_H - FIELD_H; // 184
const TILE_PX: i32 = TILE; // 32

// Кольори інтерфейсу
const C_VOID: Rgb565 = rgb(8, 10, 16);
const C_HUD_BG: Rgb565 = rgb(16, 20, 30);
const C_HUD_LINE: Rgb565 = rgb(46, 58, 82);
const C_BAR_BG: Rgb565 = rgb(20, 24, 36);
const C_BAR_LINE: Rgb565 = rgb(46, 58, 82);
const C_HP_BG: Rgb565 = rgb(56, 26, 30);
const C_HP: Rgb565 = rgb(78, 216, 110);
const C_HP_LOW: Rgb565 = rgb(236, 90, 90);
const C_MANA: Rgb565 = rgb(120, 160, 250);
const C_CAST: Rgb565 = rgb(96, 70, 170);

// ── Прямокутники / кліп ──────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    const EMPTY: Rect = Rect { x: 0, y: 0, w: 0, h: 0 };
}

const FIELD_CLIP: Rect = Rect { x: 0, y: FIELD_Y, w: SCREEN_W, h: FIELD_H };
const HUD_CLIP: Rect = Rect { x: 0, y: 0, w: SCREEN_W, h: HUD_H };
const BAR_CLIP: Rect = Rect { x: 0, y: BAR_Y, w: SCREEN_W, h: BAR_H };
const FULL_CLIP: Rect = Rect { x: 0, y: 0, w: SCREEN_W, h: SCREEN_H };
const DRAWER_CLIP: Rect = Rect { x: DRAWER_X0, y: 0, w: DRAWER_W, h: SCREEN_H };

// ── Спрайти ──────────────────────────────────────────────────────────────────

#[inline]
fn rgb565_from_u16(v: u16) -> Rgb565 {
    Rgb565::new(((v >> 11) & 0x1F) as u8, ((v >> 5) & 0x3F) as u8, (v & 0x1F) as u8)
}

fn blit(s: &Sprite, ox: i32, oy: i32, clip: Rect) {
    let x0 = ox.max(clip.x);
    let y0 = oy.max(clip.y);
    let x1 = (ox + s.w as i32).min(clip.x + clip.w);
    let y1 = (oy + s.h as i32).min(clip.y + clip.h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let fb = fb_mut();
    let sw = SCREEN_W as usize;
    let w = s.w as i32;
    for sy in y0..y1 {
        let row = (sy - oy) * w;
        let dst_row = (sy as usize) * sw;
        for sx in x0..x1 {
            let i = (row + (sx - ox)) as usize;
            let b = s.px[i >> 1];
            let ci = if i & 1 == 0 { b & 0x0F } else { b >> 4 } as usize;
            if ci != 0 {
                fb[dst_row + sx as usize] = rgb565_from_u16(s.pal[ci]);
            }
        }
    }
}

/// Накласти оверлей клітинки (індекс 1 = напівпрозорий тинт).
fn blit_tint(s: &Sprite, ox: i32, oy: i32, clip: Rect, alpha: u8) {
    let x0 = ox.max(clip.x);
    let y0 = oy.max(clip.y);
    let x1 = (ox + s.w as i32).min(clip.x + clip.w);
    let y1 = (oy + s.h as i32).min(clip.y + clip.h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let fb = fb_mut();
    let sw = SCREEN_W as usize;
    let w = s.w as i32;
    let col = rgb565_from_u16(s.pal[1]);
    for sy in y0..y1 {
        let row = (sy - oy) * w;
        let dst_row = (sy as usize) * sw;
        for sx in x0..x1 {
            let i = (row + (sx - ox)) as usize;
            let b = s.px[i >> 1];
            let ci = if i & 1 == 0 { b & 0x0F } else { b >> 4 };
            if ci != 0 {
                let k = dst_row + sx as usize;
                fb[k] = blend_rgb565(fb[k], col, alpha);
            }
        }
    }
}

#[inline]
fn cell_center(cell: usize) -> (i32, i32) {
    let x = (cell as i32) % GRID_W;
    let y = (cell as i32) / GRID_W;
    (x * TILE_PX + TILE_PX / 2, y * TILE_PX + 22)
}

// ── Швидке малювання ефектів прямо у фреймбуфер ──────────────────────────────

#[inline]
fn put_px(x: i32, y: i32, color: Rgb565, clip: Rect) {
    if x >= clip.x && y >= clip.y && x < clip.x + clip.w && y < clip.y + clip.h {
        let fb = fb_mut();
        fb[(y as usize) * (SCREEN_W as usize) + x as usize] = color;
    }
}

#[inline]
fn put_px_blend(x: i32, y: i32, color: Rgb565, alpha: u8, clip: Rect) {
    if x >= clip.x && y >= clip.y && x < clip.x + clip.w && y < clip.y + clip.h {
        let fb = fb_mut();
        let i = (y as usize) * (SCREEN_W as usize) + x as usize;
        fb[i] = blend_rgb565(fb[i], color, alpha);
    }
}

fn draw_line(x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb565, clip: Rect) {
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let steps = dx.max(dy).max(1);
    for i in 0..=steps {
        let x = x0 + (x1 - x0) * i / steps;
        let y = y0 + (y1 - y0) * i / steps;
        put_px(x, y, color, clip);
    }
}

fn draw_circle(cx: i32, cy: i32, r: i32, color: Rgb565, clip: Rect) {
    if r <= 0 {
        return;
    }
    let mut x = r;
    let mut y = 0;
    let mut err = 1 - x;
    while x >= y {
        put_px(cx + x, cy + y, color, clip);
        put_px(cx + y, cy + x, color, clip);
        put_px(cx - y, cy + x, color, clip);
        put_px(cx - x, cy + y, color, clip);
        put_px(cx - x, cy - y, color, clip);
        put_px(cx - y, cy - x, color, clip);
        put_px(cx + y, cy - x, color, clip);
        put_px(cx + x, cy - y, color, clip);
        y += 1;
        if err < 0 {
            err += 2 * y + 1;
        } else {
            x -= 1;
            err += 2 * (y - x) + 1;
        }
    }
}

const SPARK_DIRS: [(i32, i32); 8] = [
    (10, 0),
    (-10, 0),
    (0, 10),
    (0, -10),
    (7, 7),
    (-7, 7),
    (7, -7),
    (-7, -7),
];

fn draw_sparks(cx: i32, cy: i32, r: i32, color: Rgb565, clip: Rect) {
    if r <= 2 {
        return;
    }
    for (k, (dx, dy)) in SPARK_DIRS.iter().enumerate() {
        let rr = (r - (k as i32 & 1) * 2).max(2);
        let x0 = cx + dx * rr / 20;
        let y0 = cy + dy * rr / 20;
        let x1 = cx + dx * rr / 10;
        let y1 = cy + dy * rr / 10;
        draw_line(x0, y0, x1, y1, color, clip);
    }
}

fn draw_plus(x: i32, y: i32, color: Rgb565, clip: Rect) {
    put_px(x, y, color, clip);
    put_px(x - 1, y, color, clip);
    put_px(x + 1, y, color, clip);
    put_px(x, y - 1, color, clip);
    put_px(x, y + 1, color, clip);
}

// ── Анімації (візуальний replay `last_act`) ──────────────────────────────────

const AN_MOVE: u8 = 1;
const AN_STRIKE: u8 = 2;
const AN_CAST: u8 = 3;
const AN_HEAL: u8 = 4;
const STEP_MAX: usize = 4;

#[derive(Clone, Copy)]
struct AnimStep {
    kind: u8,
    actor: i8,
    target: i8,
    cell: i16,
    from: i16,
    dmg: i32,
    retal: i32,
    killed: bool,
    spell: u8,
    path: [u8; CELLS],
    path_len: u8,
    t0: u32,
    dur: u32,
}

impl AnimStep {
    const NONE: AnimStep = AnimStep {
        kind: 0,
        actor: -1,
        target: -1,
        cell: -1,
        from: -1,
        dmg: 0,
        retal: 0,
        killed: false,
        spell: 0,
        path: [0; CELLS],
        path_len: 0,
        t0: 0,
        dur: 0,
    };
}

/// Відсоток виконання кроку (0..100).
fn anim_pct(s: &AnimStep, now: u32) -> i32 {
    if s.dur == 0 {
        return 100;
    }
    (now.wrapping_sub(s.t0).min(s.dur) * 100 / s.dur) as i32
}

const STRIKE_HIT_MELEE: i32 = 36;
const STRIKE_HIT_RANGED: i32 = 55;
const STRIKE_HIT_RETAL: i32 = 74;

fn actor_shoots(game: &Game, s: &AnimStep) -> bool {
    s.actor >= 0
        && (s.actor as usize) < game.unit_count
        && game.is_shooter(s.actor as usize)
}

fn strike_hit1(game: &Game, s: &AnimStep) -> i32 {
    if actor_shoots(game, s) {
        STRIKE_HIT_RANGED
    } else {
        STRIKE_HIT_MELEE
    }
}

/// Візуальна поправка на анімацію: юніт, який у `game` вже мертвий (убитий цим
/// ударом), ще показується живим до моменту влучення; плюс HP до удару.
fn anim_vis(game: &Game, ui: &Ui, i: usize, now: u32) -> (bool, Option<i32>) {
    let mut force_alive = false;
    let mut hp_override: Option<i32> = None;
    if ui.step_n == 0 {
        return (false, None);
    }
    for k in 0..ui.step_n {
        let s = &ui.steps[k];
        if s.kind != AN_STRIKE {
            continue;
        }
        let started = k == 0 && ui.step_run;
        let pct = if started { anim_pct(s, now) } else { -1 };
        let hit1 = strike_hit1(game, s);
        let uh = &game.units[i];
        // ціль удару: до влучення показуємо ЖИВОЮ і з HP до удару
        // (навіть якщо `game` вже застосувала шкоду / смерть)
        if s.target >= 0 && s.target as usize == i && (!started || pct < hit1) {
            if s.killed {
                force_alive = true;
            }
            let hp = if s.killed {
                s.dmg.min(uh.max_hp).max(1)
            } else {
                (uh.hp + s.dmg).min(uh.max_hp).max(1)
            };
            hp_override = Some(hp);
        }
        // атакуючий, який загинув від відплати: показуємо його живим до її влучення
        if s.actor >= 0 && s.actor as usize == i && s.retal > 0 && (!started || pct < STRIKE_HIT_RETAL) {
            if !uh.alive {
                force_alive = true;
            }
            let hp = if !uh.alive {
                s.retal.min(uh.max_hp).max(1)
            } else {
                (uh.hp + s.retal).min(uh.max_hp).max(1)
            };
            hp_override = Some(hp);
        }
    }
    (force_alive, hp_override)
}

/// Зсув у напрямку `(dx, dy)` на `px` пікселів (діагональ трохи коротша).
fn lunge_offset(dx: i32, dy: i32, px: i32) -> (i32, i32) {
    let sx = dx.signum();
    let sy = dy.signum();
    if sx != 0 && sy != 0 {
        (sx * px * 7 / 10, sy * px * 7 / 10)
    } else {
        (sx * px, sy * px)
    }
}

// ── Стан UI ──────────────────────────────────────────────────────────────────

const DRAG_NONE: u8 = 0;
const DRAG_DRAWER: u8 = 1;
const DRAG_PAN: u8 = 2;

struct Ui {
    mode: u8,
    opponent: u8,
    level: usize,
    cleared: u8,
    cam_auto: bool,
    pan_paused: bool,
    cut_ins: bool,
    ai_fast: bool,
    demo: bool,
    auto_player: bool,
    cam_x: i32,
    cam_y: i32,
    cam_tx: i32,
    cam_ty: i32,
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
    pan_cam0_x: i32,
    pan_cam0_y: i32,
    // вибір
    preview_target: i8,
    info_unit: i8,
    spell_mode: bool,
    spell: u8,
    // анімація
    steps: [AnimStep; STEP_MAX],
    step_n: usize,
    step_run: bool,
    next_ai_at: u32,
    // прапорці перемалювання
    need_full: bool,
    need_field: bool,
    need_hud: bool,
    need_bar: bool,
    handle_drawn: bool,
    last_active: i8,
    last_round: u32,
    over_saved: bool,
    over_at: u32,
    want_save: bool,
    want_exit: bool,
    touched: bool,
}

impl Ui {
    fn to_saved(&self) -> Saved {
        Saved {
            cleared: self.cleared,
            opponent: self.opponent,
            camera_auto: self.cam_auto,
            cut_ins: self.cut_ins,
            ai_fast: self.ai_fast,
            level: self.level as u8,
        }
    }

    fn push_step(&mut self, s: AnimStep) {
        if self.step_n < STEP_MAX {
            self.steps[self.step_n] = s;
            self.step_n += 1;
        }
    }

    fn anim_busy(&self) -> bool {
        self.step_n > 0
    }

    fn dirty_all(&mut self) {
        self.need_field = true;
        self.need_hud = true;
        self.need_bar = true;
    }

    fn dirty_ui(&mut self) {
        self.need_hud = true;
        self.need_bar = true;
        self.need_field = true;
    }
}

// ── Кнопки нижньої панелі ────────────────────────────────────────────────────

const BTN_WAIT: BtnRect = BtnRect::new(154, BAR_Y + 4, 52, 20);
const BTN_DEFEND: BtnRect = BtnRect::new(208, BAR_Y + 4, 54, 20);
const BTN_CAST: BtnRect = BtnRect::new(264, BAR_Y + 4, 52, 20);
const BTN_END: BtnRect = BtnRect::new(154, BAR_Y + 27, 52, 20);
const BTN_CONFIRM: BtnRect = BtnRect::new(208, BAR_Y + 27, 108, 20);
const BTN_CANCEL: BtnRect = BtnRect::new(208, BAR_Y + 27, 108, 20);
const BTN_SPELL0: BtnRect = BtnRect::new(154, BAR_Y + 4, 38, 20);
const BTN_SPELL1: BtnRect = BtnRect::new(194, BAR_Y + 4, 38, 20);
const BTN_SPELL2: BtnRect = BtnRect::new(234, BAR_Y + 4, 38, 20);
const BTN_SPELL3: BtnRect = BtnRect::new(274, BAR_Y + 4, 42, 20);
const BTN_REPLAY: BtnRect = BtnRect::new(154, BAR_Y + 4, 76, 20);
const BTN_NEXT: BtnRect = BtnRect::new(236, BAR_Y + 4, 80, 20);

fn spell_btn(i: usize) -> BtnRect {
    match i {
        0 => BTN_SPELL0,
        1 => BTN_SPELL1,
        2 => BTN_SPELL2,
        _ => BTN_SPELL3,
    }
}

// Кнопки шухляди (компактна сітка 240 px)
const DR_MODE0: BtnRect = BtnRect::new(112, 34, 64, 18);
const DR_MODE1: BtnRect = BtnRect::new(180, 34, 64, 18);
const DR_MODE2: BtnRect = BtnRect::new(248, 34, 64, 18);
const DR_CPU0: BtnRect = BtnRect::new(112, 56, 54, 18);
const DR_CPU1: BtnRect = BtnRect::new(168, 56, 54, 18);
const DR_CPU2: BtnRect = BtnRect::new(224, 56, 54, 18);
const DR_CPU3: BtnRect = BtnRect::new(280, 56, 34, 18);
const DR_LVL_DN: BtnRect = BtnRect::new(112, 78, 24, 18);
const DR_LVL_UP: BtnRect = BtnRect::new(184, 78, 24, 18);
const DR_CAM: BtnRect = BtnRect::new(84, 100, 110, 18);
const DR_CUT: BtnRect = BtnRect::new(198, 100, 112, 18);
const DR_SPEED: BtnRect = BtnRect::new(84, 122, 110, 18);
const DR_MAP: BtnRect = BtnRect::new(84, 156, 64, 44);
const DR_RESTART: BtnRect = BtnRect::new(84, 214, 74, 18);
const DR_DEMO: BtnRect = BtnRect::new(160, 214, 74, 18);
const DR_EXIT: BtnRect = BtnRect::new(236, 214, 74, 18);

fn mode_name(mode: u8) -> &'static str {
    match mode {
        MODE_CAMPAIGN => "CAMPAIGN",
        MODE_SKIRMISH => "SKIRMISH",
        _ => "DEMO",
    }
}

// ── Перезапуск гри ───────────────────────────────────────────────────────────

fn start_game(ui: &mut Ui, game: &mut Game, seed: u32) {
    let mode = if ui.demo { MODE_DEMO } else { ui.mode };
    *game = Game::new_game(mode, ui.level, ui.opponent, seed);
    // ручний автохід гравця (UART `0`)
    if ui.auto_player && mode != MODE_DEMO {
        game.ai_side[0] = true;
        game.ai_tier[0] = AI_HARD;
        if game.phase == PH_PLAYER {
            game.phase = PH_AI;
        }
    }
    ui.preview_target = -1;
    ui.info_unit = -1;
    ui.spell_mode = false;
    ui.spell = 0;
    ui.step_n = 0;
    ui.step_run = false;
    ui.last_active = -1;
    ui.pan_paused = false;
    ui.last_round = 0;
    ui.over_saved = false;
    ui.over_at = 0;
    ui.need_full = true;
    ui.need_field = true;
    ui.need_hud = true;
    ui.need_bar = true;
    ui.handle_drawn = false;
    // камера — на активного юніта
    if game.active >= 0 {
        let (cx, cy) = cell_center(game.cell_of(game.active as usize));
        ui.cam_tx = (cx - SCREEN_W / 2).clamp(0, CAM_MAX_X);
        ui.cam_ty = (cy - FIELD_H / 2).clamp(0, CAM_MAX_Y);
    } else {
        ui.cam_tx = (WORLD_W - SCREEN_W) / 2;
        ui.cam_ty = (WORLD_H - FIELD_H) / 2;
    }
    ui.cam_x = ui.cam_tx;
    ui.cam_y = ui.cam_ty;
    ui.next_ai_at = 0;
    ui.dirty_ui();
}

/// Поставити в чергу візуальні кроки за `game.last_act`.
fn push_act(ui: &mut Ui, game: &Game) {
    let a = game.last_act;
    let cell_ms = if ui.ai_fast { 34 } else { 70 };
    match a.kind {
        ACT_MOVE => {
            if a.path_len > 0 {
                ui.push_step(AnimStep {
                    kind: AN_MOVE,
                    actor: a.actor,
                    from: a.from,
                    cell: a.cell,
                    path: a.path,
                    path_len: a.path_len,
                    dur: cell_ms * a.path_len as u32,
                    ..AnimStep::NONE
                });
            }
        }
        ACT_ATTACK => {
            if a.path_len > 0 {
                ui.push_step(AnimStep {
                    kind: AN_MOVE,
                    actor: a.actor,
                    from: a.from,
                    cell: a.cell,
                    path: a.path,
                    path_len: a.path_len,
                    dur: cell_ms * a.path_len as u32,
                    ..AnimStep::NONE
                });
            }
            ui.push_step(AnimStep {
                kind: AN_STRIKE,
                actor: a.actor,
                target: a.target,
                cell: a.cell,
                from: a.from,
                dmg: a.dmg,
                retal: a.retal,
                killed: a.killed,
                dur: 440,
                ..AnimStep::NONE
            });
        }
        ACT_HEAL => {
            ui.push_step(AnimStep {
                kind: AN_HEAL,
                actor: a.actor,
                target: a.target,
                dmg: a.dmg,
                dur: 420,
                ..AnimStep::NONE
            });
        }
        ACT_CAST => {
            let dur = match a.spell {
                SP_FIREBALL => 680,
                _ => 520,
            };
            ui.push_step(AnimStep {
                kind: AN_CAST,
                actor: a.actor,
                target: a.target,
                cell: a.cell,
                dmg: a.dmg,
                spell: a.spell,
                dur,
                ..AnimStep::NONE
            });
        }
        _ => {}
    }
    ui.dirty_ui();
}

/// Позиція (світові px, «ноги» юніта) з урахуванням поточної анімації.
fn unit_world_pos(game: &Game, ui: &Ui, idx: usize, now: u32) -> (i32, i32) {
    if ui.step_n > 0 && ui.step_run {
        let s = &ui.steps[0];
        let pct = anim_pct(s, now);
        if s.kind == AN_MOVE && s.actor as usize == idx {
            let (x, mut y) = path_pos(s, now);
            // легке «підстрибування» під час кроку
            if ((now / 70) & 1) == 0 {
                y -= 1;
            }
            return (x, y);
        }
        if s.kind == AN_STRIKE {
            let (cx, cy) = cell_center(game.cell_of(idx));
            if s.actor >= 0 && s.actor as usize == idx {
                let (tx, ty) = if s.target >= 0 && (s.target as usize) < game.unit_count {
                    cell_center(game.cell_of(s.target as usize))
                } else {
                    (cx, cy)
                };
                if actor_shoots(game, s) {
                    // стрілець: коротка віддача назад
                    let back = if pct < 15 {
                        pct * 100 / 15
                    } else if pct < 32 {
                        (32 - pct) * 100 / 17
                    } else {
                        0
                    };
                    let (dx, dy) = lunge_offset(tx - cx, ty - cy, 3);
                    return (cx - dx * back / 100, cy - dy * back / 100);
                }
                // меле: замах → випад наперед → повернення
                let max_lunge = 16;
                let l = if pct < STRIKE_HIT_MELEE {
                    pct * max_lunge / STRIKE_HIT_MELEE
                } else if pct < 55 {
                    max_lunge
                } else {
                    (100 - pct).max(0) * max_lunge / 45
                };
                let (dx, dy) = lunge_offset(tx - cx, ty - cy, l);
                return (cx + dx, cy + dy);
            }
            if s.target >= 0 && s.target as usize == idx {
                let (ax, ay) = if s.actor >= 0 && (s.actor as usize) < game.unit_count {
                    cell_center(game.cell_of(s.actor as usize))
                } else {
                    (cx, cy)
                };
                let (mut ox, mut oy) = (0, 0);
                // відкидання цілі після влучення
                let hit1 = strike_hit1(game, s);
                let kb = if pct < hit1 {
                    0
                } else if pct < hit1 + 12 {
                    (pct - hit1) * 5 / 12
                } else if pct < hit1 + 26 {
                    5
                } else if pct < hit1 + 40 {
                    5 * (hit1 + 40 - pct) / 14
                } else {
                    0
                };
                if kb > 0 {
                    let (dx, dy) = lunge_offset(cx - ax, cy - ay, kb);
                    ox += dx;
                    oy += dy;
                }
                // відплата: ціль сама кидається у відповідь
                if s.retal > 0 {
                    let l = if pct < 55 {
                        0
                    } else if pct < STRIKE_HIT_RETAL {
                        (pct - 55) * 12 / (STRIKE_HIT_RETAL - 55)
                    } else if pct < 84 {
                        12
                    } else {
                        (100 - pct).max(0) * 12 / 16
                    };
                    if l > 0 {
                        let (dx, dy) = lunge_offset(ax - cx, ay - cy, l);
                        ox += dx;
                        oy += dy;
                    }
                }
                return (cx + ox, cy + oy);
            }
        }
    }
    cell_center(game.cell_of(idx))
}

fn path_pos(s: &AnimStep, now: u32) -> (i32, i32) {
    let n = s.path_len as i32;
    if n <= 0 {
        let (x, y) = if s.from >= 0 {
            cell_center(s.from as usize)
        } else {
            (0, 0)
        };
        return (x, y);
    }
    let e = now.wrapping_sub(s.t0).min(s.dur) as i32;
    let total = e * n * 256 / s.dur.max(1) as i32;
    let seg = (total >> 8).clamp(0, n - 1);
    let frac = total & 255;
    let a = if seg == 0 {
        s.from.max(0) as usize
    } else {
        s.path[(seg - 1) as usize] as usize
    };
    let b = s.path[seg as usize] as usize;
    let (ax, ay) = cell_center(a);
    let (bx, by) = cell_center(b);
    (ax + (bx - ax) * frac / 256, ay + (by - ay) * frac / 256)
}

// ── Малювання: поле ──────────────────────────────────────────────────────────

fn draw_field(game: &Game, ui: &Ui, now: u32) {
    let clip = FIELD_CLIP;
    fill(0, FIELD_Y, SCREEN_W as u32, FIELD_H as u32, C_VOID);
    let cam_x = ui.cam_x;
    let cam_y = ui.cam_y;
    // тайли
    let tx0 = cam_x / TILE_PX;
    let ty0 = cam_y / TILE_PX;
    let tx1 = (cam_x + SCREEN_W - 1) / TILE_PX;
    let ty1 = (cam_y + FIELD_H - 1) / TILE_PX;
    for ty in ty0..=ty1 {
        if ty < 0 || ty >= GRID_H {
            continue;
        }
        for tx in tx0..=tx1 {
            if tx < 0 || tx >= GRID_W {
                continue;
            }
            let t = game.terrain_at(tx, ty) as usize;
            let s = &TILE_SPRITES[t.min(5)];
            blit(s, tx * TILE_PX - cam_x, ty * TILE_PX - cam_y + FIELD_Y, clip);
        }
    }

    // підсвітка та оверлеї для ходу гравця
    let human_turn = game.phase == PH_PLAYER && game.active >= 0 && !ui.spell_mode;
    let active = game.active;
    if active >= 0 && game.phase != PH_OVER {
        let ai = active as usize;
        let u = &game.units[ai];
        if human_turn && !u.acted && !game.ai_side[u.side as usize] {
            let mut dist = [u16::MAX; CELLS];
            let mut prev = [255u8; CELLS];
            game.dijkstra(ai, &mut dist, &mut prev);
            // досяжні клітинки
            if !u.moved {
                for c in 0..CELLS {
                    if game.reach_ok(ai, &dist, c) {
                        let cx = (c as i32) % GRID_W;
                        let cy = (c as i32) / GRID_W;
                        blit_tint(
                            &OVL_SPRITES[0],
                            cx * TILE_PX - cam_x,
                            cy * TILE_PX - cam_y + FIELD_Y,
                            clip,
                            150,
                        );
                    }
                }
            }
            // ворожі цілі
            for t in 0..game.unit_count {
                let tu = &game.units[t];
                if !tu.alive || tu.side == u.side {
                    continue;
                }
                if let Some((_cost, cell)) = game.attack_stand(ai, t, &dist) {
                    let start = game.cell_of(ai) as i16;
                    if cell != start {
                        let cxi = (cell as i32) % GRID_W;
                        let cyi = (cell as i32) / GRID_W;
                        blit_tint(
                            &OVL_SPRITES[2],
                            cxi * TILE_PX - cam_x,
                            cyi * TILE_PX - cam_y + FIELD_Y,
                            clip,
                            170,
                        );
                    }
                    blit_tint(
                        &OVL_SPRITES[1],
                        tu.x * TILE_PX - cam_x,
                        tu.y * TILE_PX - cam_y + FIELD_Y,
                        clip,
                        170,
                    );
                }
            }
        }
        // рамка активного юніта
        let ax = u.x * TILE_PX - cam_x;
        let ay = u.y * TILE_PX - cam_y + FIELD_Y;
        let pulse = ((now / 260) % 2) == 0;
        let col = if pulse { ACCENT_GOLD } else { rgb(200, 150, 40) };
        stroke_rect(ax, ay, TILE_PX as u32, TILE_PX as u32, col);
        stroke_rect(ax + 1, ay + 1, TILE_PX as u32 - 2, TILE_PX as u32 - 2, col);
    }

    // підсвітка коректних цілей у режимі заклинання
    if ui.spell_mode && game.phase == PH_PLAYER && game.active >= 0 && ui.spell < SP_COUNT as u8 {
        let pulse = ((now / 180) & 1) as u8;
        let alpha = if pulse == 0 { 175 } else { 115 };
        let sp = ui.spell;
        if sp == SP_FIREBALL {
            for c in 0..CELLS {
                if game.spell_target_valid(sp, c as i32) {
                    let cx = (c as i32) % GRID_W;
                    let cy = (c as i32) / GRID_W;
                    let sx = cx * TILE_PX - cam_x;
                    let sy = cy * TILE_PX - cam_y + FIELD_Y;
                    if sx > -TILE_PX && sx < SCREEN_W && sy > FIELD_Y - TILE_PX && sy < FIELD_Y + FIELD_H {
                        blit_tint(&OVL_SPRITES[1], sx, sy, clip, alpha);
                        let bc = if pulse == 0 { ACCENT_GOLD } else { ACCENT_RED };
                        stroke_rect(sx + 1, sy + 1, (TILE_PX - 2) as u32, (TILE_PX - 2) as u32, bc);
                    }
                }
            }
        } else {
            let ovl = if sp == SP_BOLT {
                &OVL_SPRITES[1]
            } else if sp == SP_HASTE {
                &OVL_SPRITES[3]
            } else {
                &OVL_SPRITES[0]
            };
            for t in 0..game.unit_count {
                if game.spell_target_valid(sp, t as i32) {
                    let tu = &game.units[t];
                    let sx = tu.x * TILE_PX - cam_x;
                    let sy = tu.y * TILE_PX - cam_y + FIELD_Y;
                    blit_tint(ovl, sx, sy, clip, alpha);
                    let bc = if pulse == 0 { ACCENT_GOLD } else { ACCENT_CYAN };
                    stroke_rect(sx, sy, TILE_PX as u32, TILE_PX as u32, bc);
                }
            }
        }
    }

    // тіні + мертві (з урахуванням анімації: ціль удару ще «жива» до влучення)
    for i in 0..game.unit_count {
        let u = &game.units[i];
        let vis_alive = if u.alive { true } else { anim_vis(game, ui, i, now).0 };
        if vis_alive {
            let (wx, wy) = unit_world_pos(game, ui, i, now);
            let sx = wx - cam_x;
            let sy = wy - cam_y + FIELD_Y;
            if sx > -20 && sx < SCREEN_W + 20 && sy > FIELD_Y - 24 && sy < FIELD_Y + FIELD_H + 24 {
                blend_fill(sx - 9, sy - 3, 18, 6, rgb(0, 0, 0), 96);
            }
        }
    }
    for i in 0..game.unit_count {
        let u = &game.units[i];
        if !u.alive && !anim_vis(game, ui, i, now).0 {
            let (wx, wy) = cell_center(cell_of_xy(u.x, u.y));
            let sx = wx - cam_x;
            let sy = wy - cam_y + FIELD_Y;
            blit(&UNIT_SPRITES[u.kind as usize][2], sx - 13, sy - 32, clip);
        }
    }

    // живі юніти в порядку зростання y (щоб нижні перекривали верхніх)
    let mut order = [0usize; MAX_UNITS];
    let mut n = 0usize;
    for i in 0..game.unit_count {
        if game.units[i].alive || anim_vis(game, ui, i, now).0 {
            order[n] = i;
            n += 1;
        }
    }
    for i in 1..n {
        let cur = order[i];
        let key = game.cell_of(cur);
        let mut j = i;
        while j > 0 && game.cell_of(order[j - 1]) > key {
            order[j] = order[j - 1];
            j -= 1;
        }
        order[j] = cur;
    }
    let act_step = if ui.step_n > 0 && ui.step_run {
        Some(&ui.steps[0])
    } else {
        None
    };
    for k in 0..n {
        let i = order[k];
        let u = &game.units[i];
        let (_, hp_over) = anim_vis(game, ui, i, now);
        let (wx, wy) = unit_world_pos(game, ui, i, now);
        let sx = wx - cam_x;
        let sy = wy - cam_y + FIELD_Y;
        let mut spr_idx = 0usize;
        let mut flash_a = 0u8;
        let mut flash_col = rgb(255, 255, 255);
        if let Some(s) = act_step {
            let pct = anim_pct(s, now);
            match s.kind {
                AN_STRIKE => {
                    let hit1 = strike_hit1(game, s);
                    if s.actor >= 0 && s.actor as usize == i {
                        if pct >= 8 && pct <= 90 {
                            spr_idx = 1;
                        }
                        if s.retal > 0 && pct >= STRIKE_HIT_RETAL && pct < STRIKE_HIT_RETAL + 18 {
                            flash_a = 130;
                        }
                    }
                    if s.target >= 0 && s.target as usize == i {
                        if s.retal > 0 && pct >= 52 && pct <= 88 {
                            spr_idx = 1;
                        }
                        if pct >= hit1 && pct < hit1 + 18 {
                            flash_a = 140;
                        }
                    }
                }
                AN_HEAL => {
                    if s.actor >= 0 && s.actor as usize == i && pct <= 85 {
                        spr_idx = 1;
                    }
                    if s.target >= 0 && s.target as usize == i && pct > 10 && pct < 75 {
                        flash_col = ACCENT_GREEN;
                        flash_a = if ((now / 90) & 1) == 0 { 55 } else { 95 };
                    }
                }
                AN_CAST => {
                    if s.actor >= 0 && s.actor as usize == i && pct <= 80 {
                        spr_idx = 1;
                    }
                }
                _ => {}
            }
        }
        let spr = &UNIT_SPRITES[u.kind as usize][spr_idx];
        let top = sy - 32;
        blit(spr, sx - 13, top, clip);
        if flash_a > 0 {
            blend_fill(sx - 9, top + 6, 18, 20, flash_col, flash_a);
        }
        // смужка HP (до влучення показуємо HP до удару)
        let disp_hp = hp_over.unwrap_or(u.hp);
        let max_hp = u.max_hp.max(1);
        let ratio = disp_hp * 100 / max_hp;
        let bw = if ratio < 35 { 18 } else { 20 };
        let bx = sx - 10;
        let by = top - 5;
        if by > FIELD_Y && bx > 0 && bx + 22 < SCREEN_W {
            fill(bx - 1, by - 1, 22, 5, rgb(12, 12, 18));
            let c = if ratio < 35 { C_HP_LOW } else { C_HP };
            let w = (bw * ratio / 100).max(1) as u32;
            fill(bx, by, w, 3, c);
            if u.defending || u.haste_ttl > 0 {
                fill(bx + 21, by - 1, 2, 5, ACCENT_CYAN);
            }
        }
        // позначка «ветеран» ★ / «стрілець»
        if u.veteran && by > FIELD_Y {
            fill(bx - 2, by, 2, 2, ACCENT_GOLD);
        }
    }

    // ціль попереднього перегляду — рамка
    if ui.preview_target >= 0 && (ui.preview_target as usize) < game.unit_count {
        let t = ui.preview_target as usize;
        let tu = &game.units[t];
        if tu.alive {
            let x = tu.x * TILE_PX - cam_x;
            let y = tu.y * TILE_PX - cam_y + FIELD_Y;
            stroke_rect(x - 1, y - 1, TILE_PX as u32 + 2, TILE_PX as u32 + 2, ACCENT_RED);
        }
    }

    // ефекти поточного кроку анімації
    if ui.step_n > 0 && ui.step_run {
        draw_step_fx(game, ui, now, cam_x, cam_y, clip);
    }

    // підказка «хто ходить» / результат
    if game.phase == PH_OVER {
        draw_over(game, ui);
    }
    // язичок меню
    let _ = clip;
}

fn torso_pos(cell: usize, cam_x: i32, cam_y: i32) -> (i32, i32) {
    let (wx, wy) = cell_center(cell);
    (wx - cam_x, wy - cam_y + FIELD_Y - 16)
}

fn target_torso(game: &Game, s: &AnimStep, cam_x: i32, cam_y: i32) -> (i32, i32) {
    if s.cell >= 0 {
        torso_pos(s.cell as usize, cam_x, cam_y)
    } else if s.target >= 0 && (s.target as usize) < game.unit_count {
        torso_pos(game.cell_of(s.target as usize), cam_x, cam_y)
    } else {
        (160, FIELD_Y + 60)
    }
}

fn actor_torso(game: &Game, s: &AnimStep, cam_x: i32, cam_y: i32) -> Option<(i32, i32)> {
    if s.actor >= 0 && (s.actor as usize) < game.unit_count {
        Some(torso_pos(game.cell_of(s.actor as usize), cam_x, cam_y))
    } else {
        None
    }
}

fn draw_heal_fx(tx: i32, ty: i32, pct: i32, dmg: i32, clip: Rect) {
    let p = pct.clamp(0, 100);
    let rad = 8 + p * 12 / 100;
    draw_circle(tx, ty, rad, ACCENT_GREEN, clip);
    draw_circle(tx, ty, rad - 4, rgb(200, 255, 210), clip);
    if p > 15 && p < 80 {
        blend_fill(tx - 10, ty - 12, 20, 24, ACCENT_GREEN, 50);
    }
    for k in 0..3 {
        let ph = (p + k * 33) % 100;
        let py = ty + 12 - ph * 34 / 100;
        let px = tx - 12 + k * 12;
        let c = if ((ph / 16 + k as i32) & 1) == 0 {
            rgb(225, 255, 225)
        } else {
            ACCENT_GREEN
        };
        draw_plus(px, py, c, clip);
    }
    if dmg > 0 && p > 10 {
        let rise = (p - 10) * 14 / 90;
        let mut lb = LineBuf::<24>::new();
        let _ = write!(lb, "+{}", dmg);
        text_centered(tx, ty - 16 - rise, lb.as_str(), FontKind::Bold, ACCENT_GREEN);
    }
}

fn draw_haste_fx(tx: i32, ty: i32, pct: i32, clip: Rect) {
    let p = pct.clamp(0, 100);
    draw_circle(tx, ty, 10 + p * 12 / 100, ACCENT_CYAN, clip);
    draw_circle(tx, ty, 4 + p * 8 / 100, rgb(205, 245, 255), clip);
    for k in 0..3 {
        let ph = (p + k * 33) % 100;
        let yy = ty + 15 - ph * 36 / 100;
        let xx = tx - 10 + k * 10;
        draw_line(xx - 4, yy + 3, xx, yy - 3, ACCENT_CYAN, clip);
        draw_line(xx + 4, yy + 3, xx, yy - 3, rgb(220, 250, 255), clip);
    }
    text_centered(tx, ty - 23, "HASTE", FontKind::Small, ACCENT_CYAN);
}

fn draw_spell_fx(
    game: &Game,
    s: &AnimStep,
    pct: i32,
    now: u32,
    cam_x: i32,
    cam_y: i32,
    clip: Rect,
) {
    let spell = s.spell as usize;
    if spell >= SP_COUNT {
        return;
    }
    let (tx, ty) = target_torso(game, s, cam_x, cam_y);
    let caster = actor_torso(game, s, cam_x, cam_y);
    let p = pct.clamp(0, 100);
    match spell {
        x if x == SP_BOLT as usize => {
            let hit_at = 46;
            if p < hit_at {
                if let Some((ax, ay)) = caster {
                    let ex = ax + (tx - ax) * p / hit_at;
                    let ey = ay + (ty - ay) * p / hit_at;
                    let segs = 6;
                    let (mut px, mut py) = (ax, ay);
                    for k in 1..=segs {
                        let x = ax + (ex - ax) * k / segs;
                        let y = ay + (ey - ay) * k / segs;
                        let wob = (((now / 33) as i32 + k) % 3 - 1) * 4;
                        let (nx, ny) = if k == segs {
                            (x, y)
                        } else if (ex - ax).abs() >= (ey - ay).abs() {
                            (x, y + wob)
                        } else {
                            (x + wob, y)
                        };
                        draw_line(px, py, nx, ny, ACCENT_CYAN, clip);
                        draw_line(px, py - 1, nx, ny - 1, rgb(240, 250, 255), clip);
                        px = nx;
                        py = ny;
                    }
                    put_px(ex, ey, rgb(255, 255, 255), clip);
                }
            }
            if p >= 40 {
                let age = (p - 40).clamp(0, 100);
                draw_sparks(tx, ty, 6 + age * 18 / 100, rgb(255, 242, 170), clip);
                draw_circle(tx, ty, 10 + age * 18 / 100, ACCENT_CYAN, clip);
            }
            if s.dmg > 0 && p >= 40 {
                let rise = (p - 40).max(0) * 14 / 100;
                let mut lb = LineBuf::<24>::new();
                let _ = write!(lb, "-{}", s.dmg);
                text_centered(tx, ty - 16 - rise, lb.as_str(), FontKind::Bold, ACCENT_GOLD);
            }
        }
        x if x == SP_HEAL as usize => {
            draw_heal_fx(tx, ty, p, s.dmg, clip);
        }
        x if x == SP_HASTE as usize => {
            draw_haste_fx(tx, ty, p, clip);
        }
        x if x == SP_FIREBALL as usize => {
            let hit_at = 45;
            if p < hit_at {
                if let Some((ax, ay)) = caster {
                    let bx = ax + (tx - ax) * p / hit_at;
                    let by = ay + (ty - ay) * p / hit_at - (p * (100 - p) * 14 / 2500);
                    let (dx, dy) = (tx - ax, ty - ay);
                    let len = dx.abs().max(dy.abs()).max(1);
                    let tail_x = bx - dx * 9 / len;
                    let tail_y = by - dy * 9 / len;
                    draw_line(tail_x, tail_y, bx, by, rgb(255, 110, 40), clip);
                    draw_line(tail_x, tail_y - 1, bx, by - 1, rgb(255, 180, 70), clip);
                    for oy in -2..=2 {
                        for ox in -2..=2 {
                            if ox * ox + oy * oy <= 5 {
                                put_px(bx + ox, by + oy, rgb(255, 196, 80), clip);
                            }
                        }
                    }
                    put_px(bx, by, rgb(255, 255, 220), clip);
                }
            }
            if p >= hit_at - 5 {
                let age = (p - (hit_at - 5)).clamp(0, 60);
                let r1 = 8 + age * 40 / 55;
                let r2 = 4 + age * 28 / 55;
                draw_circle(tx, ty, r1, rgb(255, 110, 40), clip);
                draw_circle(tx, ty, r2, rgb(255, 232, 120), clip);
                for (k, (dx, dy)) in SPARK_DIRS.iter().enumerate() {
                    let rr = (r1 - 4 + (k as i32 % 3) * 5).max(2);
                    let px = tx + dx * rr / 10;
                    let py = ty + dy * rr / 10;
                    put_px(px, py, rgb(255, 240, 160), clip);
                    put_px(px + 1, py, rgb(255, 140, 50), clip);
                    put_px(px, py + 1, rgb(255, 140, 50), clip);
                }
                if p > hit_at && p < hit_at + 22 {
                    blend_fill(tx - 24, ty - 20, 48, 40, rgb(255, 220, 140), 60);
                }
            }
            if s.dmg > 0 && p >= hit_at {
                let rise = (p - hit_at) * 14 / 100;
                let mut lb = LineBuf::<24>::new();
                let _ = write!(lb, "-{}", s.dmg);
                text_centered(tx, ty - 18 - rise, lb.as_str(), FontKind::Bold, ACCENT_GOLD);
            }
        }
        _ => {}
    }
}

fn draw_step_fx(
    game: &Game,
    ui: &Ui,
    now: u32,
    cam_x: i32,
    cam_y: i32,
    clip: Rect,
) {
    let s = &ui.steps[0];
    let pct = anim_pct(s, now);
    match s.kind {
        AN_STRIKE => {
            let shooter = actor_shoots(game, s);
            let hit1 = strike_hit1(game, s);
            let t_pos = if s.target >= 0 && (s.target as usize) < game.unit_count {
                Some(torso_pos(game.cell_of(s.target as usize), cam_x, cam_y))
            } else {
                None
            };
            let a_pos = actor_torso(game, s, cam_x, cam_y);
            if shooter {
                if pct < hit1 {
                    if let (Some((ax, ay)), Some((tx, ty))) = (a_pos, t_pos) {
                        let p = (pct * 100 / hit1).clamp(0, 100);
                        let bx = ax + (tx - ax) * p / 100;
                        let by = ay + (ty - ay) * p / 100 - (p * (100 - p) * 12 / 2500);
                        let (dx, dy) = (tx - ax, ty - ay);
                        let len = dx.abs().max(dy.abs()).max(1);
                        let tail_x = bx - dx * 8 / len;
                        let tail_y = by - dy * 8 / len;
                        draw_line(tail_x, tail_y, bx, by, ACCENT_GOLD, clip);
                        put_px(bx, by, rgb(255, 255, 255), clip);
                        put_px(bx + 1, by, rgb(255, 225, 130), clip);
                    }
                }
            }
            if pct >= hit1 {
                let age = (pct - hit1).clamp(0, 100);
                if let Some((tx, ty)) = t_pos {
                    if !shooter {
                        let l = 14 + age * 6 / 100;
                        draw_line(tx - l, ty - l, tx + l, ty + l, rgb(255, 255, 255), clip);
                        draw_line(tx - l, ty + l / 3, tx + l, ty - l / 3, ACCENT_GOLD, clip);
                    }
                    draw_sparks(tx, ty, 6 + age * 16 / 100, ACCENT_GOLD, clip);
                    if age < 22 {
                        blend_fill(tx - 10, ty - 12, 20, 24, rgb(255, 255, 255), 70);
                    }
                    if s.dmg > 0 {
                        let rise = age * 14 / 100;
                        let mut lb = LineBuf::<24>::new();
                        let _ = write!(lb, "-{}", s.dmg);
                        text_centered(tx, ty - 18 - rise, lb.as_str(), FontKind::Bold, ACCENT_RED);
                        if s.killed {
                            text_centered(tx, ty - 34 - rise, "DOWN", FontKind::Small, ACCENT_GOLD);
                        }
                    }
                }
            }
            if s.retal > 0 && pct >= STRIKE_HIT_RETAL {
                if let Some((ax, ay)) = a_pos {
                    let age = (pct - STRIKE_HIT_RETAL).clamp(0, 100);
                    draw_sparks(ax, ay, 5 + age * 10 / 100, ACCENT_CYAN, clip);
                    let mut lb = LineBuf::<24>::new();
                    let _ = write!(lb, "-{}", s.retal);
                    text_centered(ax, ay - 16 - age * 10 / 100, lb.as_str(), FontKind::Small, ACCENT_CYAN);
                }
            }
        }
        AN_HEAL => {
            if s.target >= 0 && (s.target as usize) < game.unit_count {
                let (tx, ty) = torso_pos(game.cell_of(s.target as usize), cam_x, cam_y);
                draw_heal_fx(tx, ty, pct, s.dmg, clip);
            }
        }
        AN_CAST => {
            if ui.cut_ins {
                draw_cut_in(game, ui, s, pct);
            }
            draw_spell_fx(game, s, pct, now, cam_x, cam_y, clip);
        }
        _ => {}
    }
}

fn draw_cut_in(game: &Game, ui: &Ui, s: &AnimStep, pct: i32) {
    let spell = s.spell as usize;
    if spell >= SP_COUNT || !ui.cut_ins {
        return;
    }
    // аніме-cut-in: смуга 320×54 виїжджає зліва
    let band_h = 54;
    let band_y = FIELD_Y + 22;
    let slide = if pct < 25 {
        (pct - 25) * 320 / 25
    } else if pct > 80 {
        (pct - 80) * 320 / 20
    } else {
        0
    };
    // затемнення поля
    blend_fill(0, FIELD_Y, SCREEN_W as u32, FIELD_H as u32, rgb(0, 0, 0), 120);
    let bx = slide;
    fill(bx, band_y, SCREEN_W as u32, band_h as u32, rgb(18, 22, 40));
    fill(bx, band_y, SCREEN_W as u32, 2, ACCENT_GOLD);
    fill(bx, band_y + band_h - 2, SCREEN_W as u32, 2, ACCENT_GOLD);
    // діагональні акценти, що повзуть
    for k in 0..14 {
        let x = bx + 178 + ((k * 9 + pct * 3) % 132);
        fill(x, band_y + 2, 3, band_h as u32 - 4, rgb(34, 40, 70));
    }
    // портрет героя (перший юніт сторони, що кастує)
    let caster = if s.actor >= 0 && (s.actor as usize) < game.unit_count {
        s.actor as usize
    } else {
        0
    };
    let caster_unit = if game.units[caster].alive {
        caster
    } else {
        (0..game.unit_count)
            .find(|&i| game.units[i].alive && game.units[i].side == SIDE_PLAYER)
            .unwrap_or(0)
    };
    blit(
        &UNIT_SPRITES[game.units[caster_unit].kind as usize][3],
        bx + 6,
        band_y + 5,
        FULL_CLIP,
    );
    text(bx + 58, band_y + 8, SPELL_NAME[spell], FontKind::Bold, ACCENT_GOLD);
    text(
        bx + 58,
        band_y + 30,
        if game.units[caster_unit].side == SIDE_PLAYER {
            "HERO CAST"
        } else {
            "ENEMY CAST"
        },
        FontKind::Small,
        TEXT_WHITE,
    );
}

fn draw_over(game: &Game, ui: &Ui) {
    let _ = ui;
    let r = Rect { x: 48, y: FIELD_Y + 46, w: 224, h: 76 };
    fill(r.x, r.y, r.w as u32, r.h as u32, C_BAR_BG);
    stroke_rect(r.x, r.y, r.w as u32, r.h as u32, ACCENT_GOLD);
    stroke_rect(r.x + 2, r.y + 2, r.w as u32 - 4, r.h as u32 - 4, C_HUD_LINE);
    let win = game.winner == SIDE_PLAYER;
    text_centered(
        160,
        r.y + 8,
        if win { "VICTORY" } else { "DEFEAT" },
        FontKind::Bold,
        if win { ACCENT_GOLD } else { ACCENT_RED },
    );
    let mut lb = LineBuf::<32>::new();
    let mut lb2 = LineBuf::<32>::new();
    if win {
        if game.mode == MODE_CAMPAIGN {
            let _ = write!(lb, "LEVEL {}/{} CLEARED", game.level + 1, LEVEL_COUNT);
        } else {
            let _ = write!(lb, "{} TURNED", if game.mode == MODE_DEMO { "DEMO" } else { "SKIRMISH" });
        }
    } else {
        let _ = write!(lb, "LEVEL {}/{} FAILED", game.level + 1, LEVEL_COUNT);
    }
    let _ = write!(lb2, "ROUNDS {}  REMAINING HP {}", game.round, game.material_left(SIDE_PLAYER));
    text_centered(160, r.y + 32, lb.as_str(), FontKind::Small, TEXT_WHITE);
    text_centered(160, r.y + 48, lb2.as_str(), FontKind::Small, TEXT_MUTED);
}

// ── Малювання: HUD ───────────────────────────────────────────────────────────

fn draw_hud(game: &Game, ui: &Ui) {
    fill(0, 0, SCREEN_W as u32, HUD_H as u32, C_HUD_BG);
    fill(0, HUD_H - 1, SCREEN_W as u32, 1, C_HUD_LINE);
    let clip = HUD_CLIP;
    for i in 0..game.order_len {
        let idx = game.order[i] as usize;
        let u = &game.units[idx];
        let x = 2 + i as i32 * 20;
        let y = 1;
        let border = if u.side == SIDE_PLAYER { ACCENT_CYAN } else { ACCENT_RED };
        fill(x - 1, y - 1, 22, 22, if idx == game.active as usize { ACCENT_GOLD } else { border });
        fill(x, y, 20, 20, PANEL_BG);
        if u.alive {
            blit(&UNIT_SPRITES[u.kind as usize][4], x, y, clip);
            if u.acted && !u.waited {
                blend_fill(x, y, 20, 20, rgb(0, 0, 0), 120);
            }
        } else {
            blend_fill(x, y, 20, 20, rgb(0, 0, 0), 170);
            text_centered(x + 10, y + 5, "x", FontKind::Small, TEXT_MUTED);
        }
        if u.defending {
            fill(x + 14, y + 16, 4, 4, ACCENT_CYAN);
        }
    }
    // праворуч: рівень / раунд / мана
    let mut lb = LineBuf::<24>::new();
    match game.mode {
        MODE_CAMPAIGN => {
            let _ = write!(lb, "L{}/{}", game.level + 1, LEVEL_COUNT);
        }
        MODE_SKIRMISH => {
            let _ = write!(lb, "SK L{}", ui.level + 1);
        }
        _ => {
            let _ = write!(lb, "DEMO");
        }
    }
    text(256, 2, lb.as_str(), FontKind::Small, ACCENT_GOLD);
    let mut lb2 = LineBuf::<24>::new();
    let side = game.turn_side as usize;
    let _ = write!(lb2, "M{} R{}", game.hero_mana[side], game.round);
    text(256, 12, lb2.as_str(), FontKind::Small, C_MANA);
    // хто ходить
    if game.phase != PH_OVER && game.active >= 0 {
        let s = game.units[game.active as usize].side;
        fill(252, 1, 2, 20, if s == SIDE_PLAYER { ACCENT_CYAN } else { ACCENT_RED });
        let _ = side;
    }
}

// ── Малювання: нижня панель ──────────────────────────────────────────────────

/// Анімована іконка обраного заклинання 20×20.
fn draw_spell_icon(sp: usize, x: i32, y: i32, now: u32) {
    let pulse = ((now / 140) & 1) as i32;
    fill(x, y, 20, 20, rgb(10, 12, 20));
    stroke_rect(x, y, 20, 20, ACCENT_GOLD);
    match sp {
        0 => {
            // BOLT — блискавка
            let c = if pulse == 0 { ACCENT_CYAN } else { rgb(225, 248, 255) };
            draw_line(x + 12, y + 3, x + 7, y + 9, c, BAR_CLIP);
            draw_line(x + 7, y + 9, x + 13, y + 10, ACCENT_GOLD, BAR_CLIP);
            draw_line(x + 13, y + 10, x + 8, y + 17, c, BAR_CLIP);
            put_px(x + 7, y + 9, rgb(255, 255, 255), BAR_CLIP);
        }
        1 => {
            // HEAL — пульсуючий хрест
            let s = 3 + pulse;
            fill(x + 10 - s, y + 9, (s * 2 + 1) as u32, 3, ACCENT_GREEN);
            fill(x + 9, y + 10 - s, 3, (s * 2 + 1) as u32, ACCENT_GREEN);
            put_px(x + 10, y + 10, rgb(230, 255, 230), BAR_CLIP);
        }
        2 => {
            // HASTE — шеврони, що біжать
            let off = ((now / 90) % 4) as i32;
            for k in 0..3 {
                let xx = x + 3 + ((k * 5 + off) % 12);
                draw_line(xx, y + 5, xx + 4, y + 10, ACCENT_CYAN, BAR_CLIP);
                draw_line(xx + 4, y + 10, xx, y + 15, ACCENT_CYAN, BAR_CLIP);
            }
        }
        _ => {
            // FIREBALL — пульсуюче вогняне коло
            let r = 4 + pulse;
            draw_circle(x + 10, y + 10, r, rgb(255, 120, 40), BAR_CLIP);
            draw_circle(x + 10, y + 10, (r - 2).max(1), rgb(255, 225, 110), BAR_CLIP);
            put_px(x + 10, y + 10, rgb(255, 255, 230), BAR_CLIP);
        }
    }
}

/// Картка обраного заклинання заміна картки юніта в режимі CAST.
fn draw_spell_card(game: &Game, ui: &Ui, now: u32) {
    let sp = (ui.spell as usize).min(SP_COUNT - 1);
    fill(2, BAR_Y + 2, 150, 46, PANEL_BG);
    stroke_rect(2, BAR_Y + 2, 150, 46, ACCENT_GOLD);
    draw_spell_icon(sp, 4, BAR_Y + 4, now);
    text(28, BAR_Y + 4, SPELL_NAME[sp], FontKind::Small, ACCENT_GOLD);
    let mut lb = LineBuf::<24>::new();
    let _ = write!(
        lb,
        "COST{} MANA{}",
        SPELL_COST[sp],
        game.hero_mana[game.turn_side as usize]
    );
    text(28, BAR_Y + 14, lb.as_str(), FontKind::Small, C_MANA);
    let mut lb1 = LineBuf::<32>::new();
    let mut lb2 = LineBuf::<32>::new();
    match sp {
        x if x == SP_BOLT as usize => {
            let _ = write!(lb1, "DMG{}-{} RNG{}", BOLT_MIN, BOLT_MAX, BOLT_RANGE);
            let _ = write!(lb2, "TAP ENEMY");
        }
        x if x == SP_HEAL as usize => {
            let _ = write!(lb1, "HEAL {} HP", HEAL_HP);
            let _ = write!(lb2, "TAP WOUNDED ALLY");
        }
        x if x == SP_HASTE as usize => {
            let _ = write!(lb1, "SPD+2 {} ROUNDS", HASTE_ROUNDS);
            let _ = write!(lb2, "TAP ALLY");
        }
        _ => {
            let _ = write!(lb1, "DMG{}-{} 3x3", FIRE_MIN, FIRE_MAX);
            let _ = write!(lb2, "RNG{} TAP CELL", FIRE_RANGE);
        }
    }
    text(4, BAR_Y + 27, lb1.as_str(), FontKind::Small, TEXT_WHITE);
    let hint_c = if ((now / 150) & 1) == 0 { ACCENT_CYAN } else { TEXT_MUTED };
    text(4, BAR_Y + 37, lb2.as_str(), FontKind::Small, hint_c);
}

fn draw_bar(game: &Game, ui: &Ui, now: u32) {
    fill(0, BAR_Y, SCREEN_W as u32, BAR_H as u32, C_BAR_BG);
    fill(0, BAR_Y, SCREEN_W as u32, 1, C_BAR_LINE);
    let clip = BAR_CLIP;

    // картка юніта (або обраного заклинання в режимі CAST)
    if ui.spell_mode {
        draw_spell_card(game, ui, now);
    } else {
        let idx_opt = if ui.info_unit >= 0 && (ui.info_unit as usize) < game.unit_count {
            Some(ui.info_unit as usize)
        } else if game.active >= 0 {
            Some(game.active as usize)
        } else if game.mode == MODE_CAMPAIGN || game.mode == MODE_SKIRMISH {
            (0..game.unit_count).find(|&i| game.units[i].alive && game.units[i].side == SIDE_PLAYER)
        } else {
            None
        };
        if let Some(idx) = idx_opt {
            let u = &game.units[idx];
            let st = unit_stats(u.kind);
            fill(2, BAR_Y + 2, 48, 46, PANEL_BG);
            stroke_rect(2, BAR_Y + 2, 48, 46, if u.side == SIDE_PLAYER { ACCENT_CYAN } else { ACCENT_RED });
            blit(&UNIT_SPRITES[u.kind as usize][3], 4, BAR_Y + 3, clip);
            text(53, BAR_Y + 3, st.name, FontKind::Small, TEXT_WHITE);
            let mut lb = LineBuf::<24>::new();
            let _ = write!(lb, "HP {}/{}", u.hp, u.max_hp);
            text(53, BAR_Y + 14, lb.as_str(), FontKind::Small, if u.hp * 100 / u.max_hp.max(1) < 35 { C_HP_LOW } else { C_HP });
            // смужка HP
            fill(53, BAR_Y + 25, 64, 4, C_HP_BG);
            fill(54, BAR_Y + 26, ((62 * u.hp / u.max_hp.max(1)).max(1)) as u32, 2, if u.hp * 100 / u.max_hp.max(1) < 35 { C_HP_LOW } else { C_HP });
            let mut lb2 = LineBuf::<28>::new();
            let _ = write!(lb2, "ATK{} DEF{} MV{}", game.eff_atk(idx), game.eff_def(idx), game.eff_move(idx) / COST_ORTH);
            text(53, BAR_Y + 31, lb2.as_str(), FontKind::Small, TEXT_MUTED);
            let mut lb3 = LineBuf::<28>::new();
            if u.defending {
                let _ = write!(lb3, "DEFEND ");
            }
            if u.haste_ttl > 0 {
                let _ = write!(lb3, "HASTE ");
            }
            if st.first_strike {
                let _ = write!(lb3, "FIRST ");
            }
            if st.anti_fly {
                let _ = write!(lb3, "PIKE ");
            }
            if st.heal_power > 0 {
                let _ = write!(lb3, "HEAL ");
            }
            text(53, BAR_Y + 40, lb3.as_str(), FontKind::Small, ACCENT_GOLD);
        }
    }

    // кнопки
    if game.phase == PH_OVER {
        draw_btn(BTN_REPLAY, "REPLAY", FontKind::Small, CARD_BG, TEXT_WHITE, BTN_STD_BORDER);
        let can_next = game.winner == SIDE_PLAYER && game.level + 1 < LEVEL_COUNT;
        let (bg, border) = if can_next {
            (BTN_STD_BG, ACCENT_GOLD)
        } else {
            (CARD_BG, BTN_STD_BORDER)
        };
        draw_btn(BTN_NEXT, "NEXT", FontKind::Small, bg, if can_next { TEXT_WHITE } else { TEXT_MUTED }, border);
        return;
    }
    if ui.spell_mode {
        for i in 0..SP_COUNT {
            let r = spell_btn(i);
            let ok = game.turn_side == SIDE_PLAYER && game.hero_can_cast(SIDE_PLAYER, i as u8);
            let sel = ui.spell == i as u8;
            let mut lb = LineBuf::<12>::new();
            let _ = write!(lb, "{} {}", SPELL_SHORT[i], SPELL_COST[i]);
            if ok && sel {
                // вибране заклинання — інверсія + пульсуюча рамка
                let pulse = ((now / 170) & 1) == 0;
                draw_btn(r, lb.as_str(), FontKind::Small, ACCENT_GOLD, rgb(18, 18, 28), ACCENT_GOLD);
                stroke_rect(
                    r.x + 1,
                    r.y + 1,
                    r.w - 2,
                    r.h - 2,
                    if pulse { rgb(255, 255, 255) } else { ACCENT_GOLD },
                );
            } else if ok {
                draw_btn(r, lb.as_str(), FontKind::Small, C_CAST, TEXT_WHITE, ACCENT_GOLD);
            } else {
                draw_btn(r, lb.as_str(), FontKind::Small, CARD_BG, TEXT_MUTED, rgb(40, 46, 62));
            }
        }
        draw_btn(BTN_CANCEL, "CANCEL", FontKind::Small, CARD_BG, TEXT_WHITE, BTN_STD_BORDER);
        return;
    }
    let my_turn = game.phase == PH_PLAYER && game.active >= 0 && !game.ai_side[game.turn_side as usize];
    let can_act = my_turn && !game.units[game.active as usize].acted;
    let dim = |b: BtnRect, label: &str, on: bool| {
        if on {
            draw_btn(b, label, FontKind::Small, BTN_STD_BG, TEXT_WHITE, BTN_STD_BORDER);
        } else {
            draw_btn(b, label, FontKind::Small, CARD_BG, TEXT_MUTED, rgb(40, 46, 62));
        }
    };
    dim(BTN_WAIT, "WAIT", can_act);
    dim(BTN_DEFEND, "DEFEND", can_act);
    let can_cast = my_turn && !game.hero_cast_done[0] && game.hero_mana[0] >= 2;
    dim(BTN_CAST, "CAST", can_cast);
    dim(BTN_END, "END", can_act);
    if ui.preview_target >= 0 && game.active >= 0 {
        let pv = game.preview(game.active as usize, ui.preview_target as usize);
        if pv.can_attack {
            draw_btn(BTN_CONFIRM, "CONFIRM", FontKind::Small, rgb(30, 120, 70), TEXT_WHITE, ACCENT_GREEN);
            let mut lb = LineBuf::<28>::new();
            let _ = write!(lb, "DMG{}-{} ", pv.dmg_min, pv.dmg_max);
            if pv.retal {
                let _ = write!(lb, "RET{}-{}", pv.retal_min, pv.retal_max);
            } else {
                let _ = write!(lb, "NO RET");
            }
            // рядок прогнозу замість статусів
            let idx = game.active as usize;
            let ay = BAR_Y + 40;
            fill(52, ay, 100, 10, C_BAR_BG);
            text(53, ay, lb.as_str(), FontKind::Small, if pv.kills { ACCENT_GOLD } else { ACCENT_RED });
            let _ = idx;
        }
    }
}

// ── Малювання: язичок і шухляда ──────────────────────────────────────────────

fn draw_handle(_ui: &Ui, now: u32) {
    fill(HANDLE_X, HANDLE_Y, HANDLE_W as u32, HANDLE_H as u32, PANEL_BG);
    fill(HANDLE_X, HANDLE_Y, 1, HANDLE_H as u32, BTN_STD_BORDER);
    let phase = ((now / 700) % 2) as i32;
    let c = if phase == 0 { ACCENT_GOLD } else { rgb(180, 140, 50) };
    for k in 0..3 {
        let y = HANDLE_Y + 20 + k * 8;
        fill(HANDLE_X + 3, y, 3, 1, c);
        fill(HANDLE_X + 4, y + 1, 3, 1, c);
        fill(HANDLE_X + 3, y + 2, 3, 1, c);
    }
}

fn draw_drawer(ui: &Ui, game: &Game, now: u32) {
    let x0 = SCREEN_W - ui.drawer_x;
    if ui.drawer_x > 0 {
        let w = x0.max(0) as u32;
        blend_fill(0, 0, w, SCREEN_H as u32, rgb(0, 0, 0), 110);
    }
    fill(x0, 0, ui.drawer_x as u32, SCREEN_H as u32, PANEL_BG);
    fill(x0, 0, 1, SCREEN_H as u32, BTN_STD_BORDER);
    if ui.drawer_x < DRAWER_W {
        return;
    }
    // шапка
    text(84, 5, "HEROES", FontKind::Bold, ACCENT_GOLD);
    let mut lb = LineBuf::<24>::new();
    let _ = write!(lb, "CLEARED {}/{}", ui.cleared, LEVEL_COUNT);
    text(206, 10, lb.as_str(), FontKind::Small, TEXT_MUTED);
    fill(84, 27, 230, 1, C_HUD_LINE);

    let label = |y: i32, s: &str| {
        text(84, y, s, FontKind::Small, TEXT_MUTED);
    };
    label(39, "MODE");
    let mode_sel = |m: u8| -> (Rgb565, Rgb565) {
        if ui.mode == m && !ui.demo {
            (CARD_SEL_BG, ACCENT_GOLD)
        } else {
            (CARD_BG, BTN_STD_BORDER)
        }
    };
    let (bg, bd) = mode_sel(MODE_CAMPAIGN);
    draw_btn(DR_MODE0, "CAMPAIGN", FontKind::Small, bg, TEXT_WHITE, bd);
    let (bg, bd) = mode_sel(MODE_SKIRMISH);
    draw_btn(DR_MODE1, "SKIRMISH", FontKind::Small, bg, TEXT_WHITE, bd);
    let (bg, bd) = if ui.demo || ui.mode == MODE_DEMO {
        (CARD_SEL_BG, ACCENT_GOLD)
    } else {
        (CARD_BG, BTN_STD_BORDER)
    };
    draw_btn(DR_MODE2, "DEMO", FontKind::Small, bg, TEXT_WHITE, bd);

    label(61, "CPU");
    for (i, (b, lbl)) in [
        (DR_CPU0, "EASY"),
        (DR_CPU1, "NORMAL"),
        (DR_CPU2, "HARD"),
        (DR_CPU3, "2P"),
    ]
    .iter()
    .enumerate()
    {
        let sel = ui.opponent == i as u8;
        let (bg, bd) = if sel { (CARD_SEL_BG, ACCENT_GOLD) } else { (CARD_BG, BTN_STD_BORDER) };
        draw_btn(*b, lbl, FontKind::Small, bg, TEXT_WHITE, bd);
    }

    label(83, "LVL");
    draw_btn(DR_LVL_DN, "-", FontKind::Small, CARD_BG, TEXT_WHITE, BTN_STD_BORDER);
    draw_btn(DR_LVL_UP, "+", FontKind::Small, CARD_BG, TEXT_WHITE, BTN_STD_BORDER);
    let mut lb = LineBuf::<20>::new();
    let _ = write!(lb, "{}/{}", ui.level + 1, LEVEL_COUNT);
    text_centered(160, 83, lb.as_str(), FontKind::Small, TEXT_WHITE);

    let (bg, bd) = if ui.cam_auto { (CARD_SEL_BG, ACCENT_GOLD) } else { (CARD_BG, BTN_STD_BORDER) };
    draw_btn(DR_CAM, if ui.cam_auto { "CAM AUTO" } else { "CAM FREE" }, FontKind::Small, bg, TEXT_WHITE, bd);
    let (bg, bd) = if ui.cut_ins { (CARD_SEL_BG, ACCENT_GOLD) } else { (CARD_BG, BTN_STD_BORDER) };
    draw_btn(DR_CUT, if ui.cut_ins { "CUT-IN ON" } else { "CUT-IN OFF" }, FontKind::Small, bg, TEXT_WHITE, bd);
    let (bg, bd) = if ui.ai_fast { (CARD_SEL_BG, ACCENT_GOLD) } else { (CARD_BG, BTN_STD_BORDER) };
    draw_btn(DR_SPEED, if ui.ai_fast { "AI FAST" } else { "AI SLOW" }, FontKind::Small, bg, TEXT_WHITE, bd);

    // міні-карта 64×44 (16×11 по 4 px)
    label(146, "MAP");
    let mx = DR_MAP.x;
    let my = DR_MAP.y;
    for y in 0..GRID_H {
        for x in 0..GRID_W {
            let t = game.terrain_at(x, y);
            let c = match t {
                T_GRASS => rgb(58, 110, 56),
                T_PATH => rgb(160, 142, 100),
                T_STONE => rgb(126, 128, 138),
                T_BUSH => rgb(40, 88, 46),
                T_ROCK => rgb(84, 84, 96),
                _ => rgb(44, 96, 170),
            };
            fill(mx + x * 4, my + y * 4, 4, 4, c);
        }
    }
    for i in 0..game.unit_count {
        let u = &game.units[i];
        if !u.alive {
            continue;
        }
        let c = if u.side == SIDE_PLAYER {
            if i as i8 == game.active { ACCENT_GOLD } else { ACCENT_CYAN }
        } else {
            ACCENT_RED
        };
        fill(mx + u.x * 4, my + u.y * 4, 4, 4, c);
    }
    stroke_rect(
        mx + ui.cam_x * 64 / WORLD_W,
        my + ui.cam_y * 44 / WORLD_H,
        (320 * 64 / WORLD_W) as u32,
        (168 * 44 / WORLD_H + 1) as u32,
        ACCENT_GOLD,
    );
    stroke_rect(mx - 1, my - 1, 66, 46, BTN_STD_BORDER);

    text(154, 152, "SWIPE RIGHT", FontKind::Small, TEXT_MUTED);
    text(154, 163, "EDGE = MENU", FontKind::Small, TEXT_MUTED);
    text(154, 174, "TAP MAP = CAM", FontKind::Small, TEXT_MUTED);
    text(154, 185, "SWIPE > CLOSE", FontKind::Small, TEXT_MUTED);
    let mut lb2 = LineBuf::<28>::new();
    let _ = write!(lb2, "ROUND {}  {}", game.round, if game.turn_side == 0 { "PLAYER" } else { "ENEMY" });
    text(154, 196, lb2.as_str(), FontKind::Small, ACCENT_GOLD);

    draw_btn(DR_RESTART, "RESTART", FontKind::Small, CARD_BG, TEXT_WHITE, BTN_STD_BORDER);
    let (bg, bd) = if ui.demo || ui.mode == MODE_DEMO {
        (BTN_STD_BG, ACCENT_GOLD)
    } else {
        (BTN_STD_BG, BTN_STD_BORDER)
    };
    draw_btn(DR_DEMO, if ui.demo { "DEMO ON" } else { "DEMO" }, FontKind::Small, bg, TEXT_WHITE, bd);
    draw_btn(DR_EXIT, "EXIT", FontKind::Small, BTN_STD_BG, TEXT_WHITE, ACCENT_RED);
    let _ = now;
}

// ── Обробка подій: тач ───────────────────────────────────────────────────────

fn clamp_cam(x: i32, y: i32) -> (i32, i32) {
    (x.clamp(0, CAM_MAX_X), y.clamp(0, CAM_MAX_Y))
}

fn center_on(ui: &mut Ui, game: &Game, idx: usize) {
    let (wx, wy) = cell_center(game.cell_of(idx));
    let (tx, ty) = clamp_cam(wx - SCREEN_W / 2, wy - FIELD_H / 2);
    ui.cam_tx = tx;
    ui.cam_ty = ty;
}

fn tap_bar(ui: &mut Ui, game: &mut Game, hw: &mut Board, p: Point) {
    if game.phase == PH_OVER {
        if BTN_REPLAY.contains(p) {
            start_game(ui, game, hw.rng.random());
            return;
        }
        if BTN_NEXT.contains(p) && game.winner == SIDE_PLAYER && game.level + 1 < LEVEL_COUNT {
            ui.level = (game.level + 1).min(LEVEL_COUNT - 1);
            start_game(ui, game, hw.rng.random());
            return;
        }
        return;
    }
    if ui.spell_mode {
        for i in 0..SP_COUNT {
            if spell_btn(i).contains(p) {
                if game.turn_side == SIDE_PLAYER && game.hero_can_cast(SIDE_PLAYER, i as u8) {
                    ui.spell = i as u8;
                    ui.preview_target = -1;
                }
                ui.dirty_ui();
                return;
            }
        }
        if BTN_CANCEL.contains(p) {
            ui.spell_mode = false;
            ui.dirty_ui();
        }
        return;
    }
    if ui.step_n > 0 || game.phase != PH_PLAYER || game.active < 0 {
        return;
    }
    let ai = game.active as usize;
    if game.ai_side[game.units[ai].side as usize] || game.units[ai].acted {
        return;
    }
    if BTN_WAIT.contains(p) {
        if game.act_wait(ai) {
            push_act(ui, game);
        }
        ui.preview_target = -1;
        ui.dirty_ui();
    } else if BTN_DEFEND.contains(p) {
        if game.act_defend(ai) {
            push_act(ui, game);
        }
        ui.preview_target = -1;
        ui.dirty_ui();
    } else if BTN_CAST.contains(p) {
        if !game.hero_cast_done[0] && game.hero_mana[0] >= 2 {
            ui.spell_mode = true;
            ui.spell = (0..SP_COUNT)
                .find(|&i| game.hero_can_cast(SIDE_PLAYER, i as u8))
                .unwrap_or(0) as u8;
            ui.preview_target = -1;
        }
        ui.dirty_ui();
    } else if BTN_END.contains(p) {
        if game.act_end(ai) {
            push_act(ui, game);
        }
        ui.preview_target = -1;
        ui.dirty_ui();
    } else if BTN_CONFIRM.contains(p) && ui.preview_target >= 0 {
        let t = ui.preview_target as usize;
        ui.preview_target = -1;
        if game.act_attack(ai, t) {
            push_act(ui, game);
        }
        ui.dirty_ui();
    }
}

fn tap_field(ui: &mut Ui, game: &mut Game, p: Point) {
    let wx = p.x + ui.cam_x;
    let wy = p.y - FIELD_Y + ui.cam_y;
    if wx < 0 || wy < 0 || wx >= WORLD_W || wy >= WORLD_H {
        return;
    }
    let cx = wx / TILE_PX;
    let cy = wy / TILE_PX;
    let cell = cell_of_xy(cx, cy);
    // режим заклинання: тап по цілі
    if ui.spell_mode {
        let target: i32 = if ui.spell == SP_FIREBALL {
            cell as i32
        } else if let Some(ti) = game.unit_at(cx, cy) {
            ti as i32
        } else {
            -1
        };
        if target >= 0 && game.spell_target_valid(ui.spell, target) {
            let sp = ui.spell;
            if game.cast_spell(sp, target) {
                push_act(ui, game);
                ui.spell_mode = false;
            }
        }
        ui.dirty_ui();
        return;
    }
    if game.phase != PH_PLAYER || game.active < 0 || ui.step_n > 0 {
        // тап по юніту — показати картку
        if let Some(ti) = game.unit_at(cx, cy) {
            ui.info_unit = ti as i8;
            ui.dirty_ui();
        }
        return;
    }
    let ai = game.active as usize;
    if game.ai_side[game.units[ai].side as usize] || game.units[ai].acted {
        return;
    }
    // підтвердження/скасування preview
    if ui.preview_target >= 0 {
        let t = ui.preview_target as usize;
        if game.unit_at(cx, cy) == Some(t) {
            ui.preview_target = -1;
            if game.act_attack(ai, t) {
                push_act(ui, game);
            }
            ui.dirty_ui();
            return;
        }
        ui.preview_target = -1;
    }
    if let Some(ti) = game.unit_at(cx, cy) {
        if ti == ai {
            ui.info_unit = -1;
        } else if game.units[ti].side != game.units[ai].side {
            let pv = game.preview(ai, ti);
            if pv.can_attack {
                ui.preview_target = ti as i8;
            } else {
                ui.info_unit = ti as i8;
            }
        } else {
            ui.info_unit = ti as i8;
        }
        ui.dirty_ui();
        return;
    }
    // рух по порожній клітинці
    if !game.units[ai].moved {
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        game.dijkstra(ai, &mut dist, &mut prev);
        if game.reach_ok(ai, &dist, cell) {
            if game.act_move(ai, cell as i16) {
                push_act(ui, game);
            }
            ui.dirty_ui();
        }
    }
}

fn restart_level(ui: &mut Ui, game: &mut Game, hw: &mut Board) {
    start_game(ui, game, hw.rng.random());
}

fn tap_drawer(ui: &mut Ui, game: &mut Game, hw: &mut Board, p: Point) {
    let close = |ui: &mut Ui| {
        ui.drawer_x = 0;
        ui.need_full = true;
    };
    if DR_MODE0.contains(p) {
        ui.mode = MODE_CAMPAIGN;
        ui.demo = false;
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_MODE1.contains(p) {
        ui.mode = MODE_SKIRMISH;
        ui.demo = false;
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_MODE2.contains(p) {
        ui.demo = !ui.demo || ui.mode != MODE_DEMO;
        if ui.demo {
            ui.mode = MODE_DEMO;
        } else {
            ui.mode = MODE_CAMPAIGN;
        }
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_CPU0.contains(p) || DR_CPU1.contains(p) || DR_CPU2.contains(p) || DR_CPU3.contains(p) {
        ui.opponent = if DR_CPU0.contains(p) {
            OPP_EASY
        } else if DR_CPU1.contains(p) {
            OPP_NORMAL
        } else if DR_CPU2.contains(p) {
            OPP_HARD
        } else {
            OPP_2P
        };
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_LVL_DN.contains(p) {
        ui.level = ui.level.saturating_sub(1);
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_LVL_UP.contains(p) {
        ui.level = (ui.level + 1).min(LEVEL_COUNT - 1);
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_CAM.contains(p) {
        ui.cam_auto = !ui.cam_auto;
        ui.dirty_ui();
    } else if DR_CUT.contains(p) {
        ui.cut_ins = !ui.cut_ins;
        ui.dirty_ui();
    } else if DR_SPEED.contains(p) {
        ui.ai_fast = !ui.ai_fast;
        ui.dirty_ui();
    } else if DR_RESTART.contains(p) {
        restart_level(ui, game, hw);
        close(ui);
    } else if DR_DEMO.contains(p) {
        ui.demo = !ui.demo;
        if ui.demo {
            ui.mode = MODE_DEMO;
        } else if ui.mode == MODE_DEMO {
            ui.mode = MODE_CAMPAIGN;
        }
        start_game(ui, game, hw.rng.random());
        close(ui);
    } else if DR_EXIT.contains(p) {
        ui.want_exit = true;
    } else if DR_MAP.contains(p) {
        let mc = ((p.x - DR_MAP.x) / 4).clamp(0, GRID_W - 1);
        let mr = ((p.y - DR_MAP.y) / 4).clamp(0, GRID_H - 1);
        let (tx, ty) = clamp_cam(mc * TILE_PX + 16 - SCREEN_W / 2, mr * TILE_PX + 16 - FIELD_H / 2);
        ui.cam_tx = tx;
        ui.cam_ty = ty;
        ui.cam_auto = false;
        ui.need_full = true;
    }
    ui.need_full = ui.need_full || ui.drawer_x > 0;
    ui.dirty_ui();
}

fn on_press(ui: &mut Ui, game: &mut Game, hw: &mut Board, x: i32, _y: i32) {
    ui.moved = false;
    ui.touched = true;
    // шухляда (відкрита або відкривається з правого краю; орієнтуємось на перший дотик
    // ui.sx, бо палець за час антидригу вже встигає зсунутися вліво)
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
    ui.drag = DRAG_NONE;
    ui.pan_cam0_x = ui.cam_x;
    ui.pan_cam0_y = ui.cam_y;
    let _ = (game, hw);
}

fn on_move(ui: &mut Ui, x: i32, y: i32) {
    ui.touched = true;
    match ui.drag {
        DRAG_DRAWER => {
            let dx = ui.sx - x;
            if dx.abs() > 4 {
                ui.moved = true;
            }
            ui.drawer_x = (ui.drawer_start + dx).clamp(0, DRAWER_W);
            ui.need_full = true;
        }
        DRAG_PAN => {
            let dx = x - ui.sx;
            let dy = y - ui.sy;
            let (nx, ny) = clamp_cam(ui.pan_cam0_x - dx, ui.pan_cam0_y - dy);
            if nx != ui.cam_x || ny != ui.cam_y {
                ui.cam_x = nx;
                ui.cam_y = ny;
                ui.cam_tx = nx;
                ui.cam_ty = ny;
                ui.need_field = true;
            }
        }
        _ => {
            if (x - ui.sx).abs() > 6 || (y - ui.sy).abs() > 6 {
                ui.moved = true;
                if ui.sy >= FIELD_Y && ui.sy < BAR_Y {
                    ui.drag = DRAG_PAN;
                    ui.pan_paused = true;
                    let dx = x - ui.sx;
                    let dy = y - ui.sy;
                    let (nx, ny) = clamp_cam(ui.pan_cam0_x - dx, ui.pan_cam0_y - dy);
                    ui.cam_x = nx;
                    ui.cam_y = ny;
                    ui.cam_tx = nx;
                    ui.cam_ty = ny;
                    ui.need_field = true;
                }
            }
        }
    }
}

fn on_release(ui: &mut Ui, game: &mut Game, hw: &mut Board, x: i32, y: i32, now: u32) {
    ui.touched = true;
    match ui.drag {
        DRAG_DRAWER => {
            let was_open = ui.drawer_start >= DRAWER_W;
            if !ui.moved {
                if was_open {
                    if x < DRAWER_X0 {
                        // тап по затемненій частині — закрити
                        ui.drawer_x = 0;
                        ui.need_full = true;
                    } else {
                        tap_drawer(ui, game, hw, Point::new(x, y));
                    }
                } else {
                    // тап по язичку/краю (без свайпу) — відкрити шухляду
                    ui.drawer_x = if ui.sx >= SCREEN_W - EDGE_ZONE { DRAWER_W } else { 0 };
                    ui.need_full = true;
                }
            } else {
                ui.drawer_x = if ui.drawer_x > DRAWER_W / 3 { DRAWER_W } else { 0 };
                ui.need_full = true;
            }
            ui.drag = DRAG_NONE;
            let _ = now;
            return;
        }
        DRAG_PAN => {
            ui.drag = DRAG_NONE;
            return;
        }
        _ => {}
    }
    ui.drag = DRAG_NONE;
    if ui.drawer_x >= DRAWER_W {
        tap_drawer(ui, game, hw, Point::new(x, y));
        return;
    }
    if ui.drawer_x > 0 {
        if x < DRAWER_X0 {
            ui.drawer_x = 0;
            ui.need_full = true;
        }
        return;
    }
    let p = Point::new(x, y);
    if y >= BAR_Y {
        tap_bar(ui, game, hw, p);
    } else if y >= FIELD_Y {
        tap_field(ui, game, p);
    } else if y >= 0 {
        // тап по стрічці ініціативи — показати юніта і навести камеру
        let slot = (x - 2) / 20;
        if slot >= 0 && (slot as usize) < game.order_len {
            let idx = game.order[slot as usize] as usize;
            ui.info_unit = idx as i8;
            center_on(ui, game, idx);
            ui.need_full = true;
        }
    }
    ui.dirty_ui();
}

// ── Тач-опитування (антидригінг як у billiard) ───────────────────────────────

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
                on_press(ui, game, hw, x, y);
            }
        } else if x != ui.last_x || y != ui.last_y {
            ui.last_x = x;
            ui.last_y = y;
            on_move(ui, x, y);
        }
    } else if ui.was_down {
        ui.was_down = false;
        if ui.stable >= 2 {
            on_release(ui, game, hw, ui.last_x, ui.last_y, now);
        } else {
            ui.drag = DRAG_NONE;
        }
        ui.stable = 0;
    }
}

// ── UART ─────────────────────────────────────────────────────────────────────

fn handle_uart(ch: u8, game: &mut Game, ui: &mut Ui, hw: &mut Board) -> bool {
    match ch {
        b'D' | b'd' => {
            ui.demo = !ui.demo;
            ui.mode = if ui.demo { MODE_DEMO } else { MODE_CAMPAIGN };
            start_game(ui, game, hw.rng.random());
            println!("HEROES: demo={}", ui.demo);
            true
        }
        b'S' | b's' => {
            let mut alive_p = 0;
            let mut alive_e = 0;
            for i in 0..game.unit_count {
                let u = &game.units[i];
                if u.alive {
                    if u.side == SIDE_PLAYER {
                        alive_p += 1;
                    } else {
                        alive_e += 1;
                    }
                }
            }
            println!(
                "HEROES: mode={} level={}/{} round={} side={} active={} phase={} units p={} e={} mana=({},{}) cleared={} winner={}",
                mode_name(game.mode),
                game.level + 1,
                LEVEL_COUNT,
                game.round,
                game.turn_side,
                game.active,
                game.phase,
                alive_p,
                alive_e,
                game.hero_mana[0],
                game.hero_mana[1],
                ui.cleared,
                game.winner
            );
            true
        }
        b'N' | b'n' => {
            ui.level = (ui.level + 1).min(LEVEL_COUNT - 1);
            start_game(ui, game, hw.rng.random());
            println!("HEROES: level={}", ui.level + 1);
            true
        }
        b'P' | b'p' => {
            ui.level = ui.level.saturating_sub(1);
            start_game(ui, game, hw.rng.random());
            println!("HEROES: level={}", ui.level + 1);
            true
        }
        b'R' | b'r' => {
            restart_level(ui, game, hw);
            println!("HEROES: restart");
            true
        }
        b'0' => {
            ui.auto_player = !ui.auto_player;
            apply_auto(ui, game);
            println!("HEROES: auto_player={}", ui.auto_player);
            true
        }
        b'E' | b'e' => {
            if game.phase == PH_PLAYER && game.active >= 0 && !game.units[game.active as usize].acted {
                let ai = game.active as usize;
                if game.act_end(ai) {
                    push_act(ui, game);
                }
            }
            true
        }
        b'W' | b'w' => {
            if game.phase == PH_PLAYER && game.active >= 0 {
                let ai = game.active as usize;
                if game.act_wait(ai) {
                    push_act(ui, game);
                }
            }
            true
        }
        b'F' | b'f' => {
            if game.phase == PH_PLAYER && game.active >= 0 {
                let ai = game.active as usize;
                if game.act_defend(ai) {
                    push_act(ui, game);
                }
            }
            true
        }
        b'C' | b'c' => {
            // наступне доступне заклинання по першій коректній цілі
            if game.phase == PH_PLAYER && game.active >= 0 && !game.hero_cast_done[0] {
                let mut done = false;
                for sp in 0..SP_COUNT as u8 {
                    if game.hero_can_cast(SIDE_PLAYER, sp) {
                        // ціль
                        let mut target: i32 = -1;
                        if sp == SP_FIREBALL {
                            for c in 0..CELLS {
                                let (e, own) = game.fireball_hits(c);
                                if e > 0 && own == 0 && game.spell_target_valid(sp, c as i32) {
                                    target = c as i32;
                                    break;
                                }
                            }
                        } else {
                            for t in 0..game.unit_count {
                                if game.spell_target_valid(sp, t as i32) {
                                    target = t as i32;
                                    break;
                                }
                            }
                        }
                        if target >= 0 && game.cast_spell(sp, target) {
                            push_act(ui, game);
                            println!("HEROES: cast {}", SPELL_NAME[sp as usize]);
                            done = true;
                            break;
                        }
                    }
                }
                if !done {
                    println!("HEROES: немає доступної цілі для заклинання");
                }
            }
            true
        }
        b'A' | b'a' => {
            if game.phase == PH_PLAYER && game.active >= 0 {
                let ai = game.active as usize;
                let mut dist = [u16::MAX; CELLS];
                let mut prev = [255u8; CELLS];
                game.dijkstra(ai, &mut dist, &mut prev);
                let mut best: Option<usize> = None;
                for t in 0..game.unit_count {
                    if game.units[t].alive && game.units[t].side != game.units[ai].side {
                        if game.attack_stand(ai, t, &dist).is_some() {
                            best = Some(t);
                            break;
                        }
                    }
                }
                if let Some(t) = best {
                    if game.act_attack(ai, t) {
                        push_act(ui, game);
                        println!("HEROES: attack target={} dmg={}", t, game.last_act.dmg);
                    }
                } else {
                    println!("HEROES: немає цілі в досяжності");
                }
            }
            true
        }
        b'K' | b'k' => {
            // убити всіх ворогів (тест перемоги)
            for i in 0..game.unit_count {
                if game.units[i].side == SIDE_ENEMY {
                    game.units[i].hp = 0;
                    game.units[i].alive = false;
                }
            }
            game.force_check();
            println!("HEROES: K — усіх ворогів прибрано, winner={}", game.winner);
            ui.need_full = true;
            true
        }
        b'T' | b't' => {
            let side = game.turn_side;
            let a = game.active;
            let ev = if a >= 0 { game.eval_side(side) } else { 0 };
            println!(
                "HEROES: eval side={} = {} active={} candidates_ok={}",
                side,
                ev,
                a,
                a >= 0
            );
            true
        }
        _ => false,
    }
}

/// Увімкнути/вимкнути автохід гравця (UART `0`): AI керує стороною 0.
fn apply_auto(ui: &mut Ui, game: &mut Game) {
    if game.mode == MODE_DEMO {
        return;
    }
    if ui.auto_player {
        game.ai_side[0] = true;
        game.ai_tier[0] = AI_HARD;
        if game.active >= 0 && game.units[game.active as usize].side == SIDE_PLAYER {
            game.phase = PH_AI;
        }
    } else if game.mode != MODE_DEMO {
        // 2P: жодна сторона не ШІ; інакше ШІ лише за ворога
        if game.mode == MODE_SKIRMISH && ui.opponent == OPP_2P {
            game.ai_side[0] = false;
        } else {
            game.ai_side[0] = false;
        }
        if game.active >= 0 && game.units[game.active as usize].side == SIDE_PLAYER {
            game.phase = PH_PLAYER;
        }
    }
}

// ── Рендер-цикл ──────────────────────────────────────────────────────────────

fn render(hw: &mut Board, ui: &mut Ui, game: &Game, now: u32) {
    if ui.need_full {
        fill(0, 0, SCREEN_W as u32, SCREEN_H as u32, C_VOID);
        draw_field(game, ui, now);
        draw_hud(game, ui);
        draw_bar(game, ui, now);
        if ui.drawer_x > 0 {
            draw_drawer(ui, game, now);
        } else {
            draw_handle(ui, now);
            ui.handle_drawn = true;
        }
        hw.present_all();
        ui.need_full = false;
        ui.need_field = false;
        ui.need_hud = false;
        ui.need_bar = false;
        return;
    }
    let drawer_open = ui.drawer_x > 0;
    if ui.need_field {
        draw_field(game, ui, now);
        if drawer_open {
            draw_drawer(ui, game, now);
        } else {
            draw_handle(ui, now);
        }
        hw.present_rect(0, FIELD_Y as u16, SCREEN_W as u16, FIELD_H as u16);
        ui.need_field = false;
    }
    if ui.need_hud && !drawer_open {
        draw_hud(game, ui);
        hw.present_rect(0, 0, SCREEN_W as u16, HUD_H as u16);
        ui.need_hud = false;
    }
    if ui.need_bar && !drawer_open {
        draw_bar(game, ui, now);
        hw.present_rect(0, BAR_Y as u16, SCREEN_W as u16, BAR_H as u16);
        ui.need_bar = false;
    }
}

// ── Точка входу ──────────────────────────────────────────────────────────────

#[esp_hal::main]
fn main() -> ! {
    let mut hw = Board::init();
    let (run, failed) = Game::selftest();
    println!("HEROES: selftest {}/{} failed={}", run - failed, run, failed);

    let raw = hw.load_best(SAVE_FILE);
    let saved = unpack_save(raw).unwrap_or(Saved {
        cleared: 0,
        opponent: OPP_HARD,
        camera_auto: true,
        cut_ins: true,
        ai_fast: false,
        level: 0,
    });
    let mut ui = Ui {
        mode: MODE_CAMPAIGN,
        opponent: saved.opponent,
        level: (saved.level as usize).min(LEVEL_COUNT - 1),
        cleared: saved.cleared,
        cam_auto: saved.camera_auto,
        pan_paused: false,
        cut_ins: saved.cut_ins,
        ai_fast: saved.ai_fast,
        demo: false,
        auto_player: false,
        cam_x: 0,
        cam_y: 0,
        cam_tx: 0,
        cam_ty: 0,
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
        pan_cam0_x: 0,
        pan_cam0_y: 0,
        preview_target: -1,
        info_unit: -1,
        spell_mode: false,
        spell: 0,
        steps: [AnimStep::NONE; STEP_MAX],
        step_n: 0,
        step_run: false,
        next_ai_at: 0,
        need_full: true,
        need_field: true,
        need_hud: true,
        need_bar: true,
        handle_drawn: false,
        last_active: -1,
        last_round: 0,
        over_saved: false,
        over_at: 0,
        want_save: false,
        want_exit: false,
        touched: false,
    };
    ui.demo = hw.start_in_demo(cfg!(feature = "demo"));
    if ui.demo {
        ui.mode = MODE_DEMO;
    } else if saved.cleared > 0 && ui.level == 0 {
        ui.level = (saved.cleared as usize).min(LEVEL_COUNT - 1);
    }

    let mut game = Game::new_game(
        if ui.demo { MODE_DEMO } else { ui.mode },
        ui.level,
        ui.opponent,
        hw.rng.random(),
    );
    start_game(&mut ui, &mut game, hw.rng.random());

    let t_base = Instant::now();
    let t0 = Instant::now();
    render(&mut hw, &mut ui, &game, 0);
    println!(
        "HEROES: старт, повний кадр = {} ms, mode={}, level={}, opponent={}, demo={}, cleared={}",
        elapsed_ms(t0),
        mode_name(game.mode),
        game.level + 1,
        ui.opponent,
        ui.demo,
        ui.cleared
    );

    let mut last_touch: u32 = 0;
    let mut last_anim_tick: u32 = 0;
    let mut last_active_seen: i8 = -2;

    loop {
        let now = elapsed_ms(t_base);

        // ── UART
        while let Some(ch) = hw.poll_uart_byte() {
            match ch {
                b'X' | b'x' | b'Q' | b'q' => {
                    ui.want_save = true;
                    println!(
                        "HEROES: вихід у GameLauncher (level={}, cleared={})",
                        game.level + 1,
                        ui.cleared
                    );
                    hw.save_best(SAVE_FILE, pack_save(&ui.to_saved()));
                    hw.exit_to_launcher();
                }
                other => {
                    if handle_uart(other, &mut game, &mut ui, &mut hw) {
                        ui.touched = true;
                        ui.need_full = true;
                    }
                }
            }
        }

        // ── Анімації: старт/перехід кроку
        if ui.step_n > 0 {
            if !ui.step_run {
                ui.steps[0].t0 = now;
                ui.step_run = true;
            }
            let s = ui.steps[0];
            if now.wrapping_sub(s.t0) >= s.dur {
                for i in 0..STEP_MAX - 1 {
                    ui.steps[i] = ui.steps[i + 1];
                }
                ui.steps[STEP_MAX - 1] = AnimStep::NONE;
                ui.step_n -= 1;
                ui.step_run = false;
                ui.dirty_ui();
            }
        } else {
            ui.step_run = false;
        }

        // ── Камера: плавне доведення
        if ui.cam_x != ui.cam_tx || ui.cam_y != ui.cam_ty {
            let dx = (ui.cam_tx - ui.cam_x).clamp(-20, 20);
            let dy = (ui.cam_ty - ui.cam_y).clamp(-20, 20);
            ui.cam_x += dx;
            ui.cam_y += dy;
            if ui.cam_x != ui.cam_tx || ui.cam_y != ui.cam_ty {
                ui.cam_x += (ui.cam_tx - ui.cam_x).signum() * ((ui.cam_tx - ui.cam_x).abs().min(1));
                ui.cam_y += (ui.cam_ty - ui.cam_y).signum() * ((ui.cam_ty - ui.cam_y).abs().min(1));
            }
            ui.need_field = true;
        }

        // ── Зміна активного юніта: камера за ним + оновити HUD
        if game.active != last_active_seen {
            last_active_seen = game.active;
            ui.preview_target = -1;
            ui.spell_mode = false;
            ui.info_unit = -1;
            ui.pan_paused = false;
            ui.dirty_ui();
            if ui.cam_auto && game.active >= 0 {
                center_on(&mut ui, &game, game.active as usize);
            }
        }
        if game.round != ui.last_round {
            ui.last_round = game.round;
            ui.need_hud = true;
        }

        // ── ШІ / DEMO
        if ui.drawer_x == 0 && ui.step_n == 0 && game.phase == PH_AI && now >= ui.next_ai_at {
            let t_ai = Instant::now();
            if game.ai_step() {
                push_act(&mut ui, &game);
                ui.next_ai_at = now + if ui.ai_fast || ui.demo { 16 } else { 70 };
                let _ = elapsed_ms(t_ai);
            }
        }
        // ── Тач (20 Гц достатньо; антидригінг усередині)
        if now.wrapping_sub(last_touch) >= 16 {
            last_touch = now;
            poll_touch(&mut hw, &mut ui, &mut game, now);
        }

        // ── Кінець партії: зберегти прогрес
        if game.phase == PH_OVER && !ui.over_saved {
            ui.over_saved = true;
            ui.over_at = now;
            if game.winner == SIDE_PLAYER {
                let reached = (game.level + 1) as u8;
                if game.mode == MODE_CAMPAIGN && reached > ui.cleared {
                    ui.cleared = reached;
                }
                if ui.cleared > LEVEL_COUNT as u8 {
                    ui.cleared = LEVEL_COUNT as u8;
                }
            }
            ui.want_save = true;
            println!(
                "HEROES: партія завершена winner={} level={} rounds={} cleared={}",
                game.winner,
                game.level + 1,
                game.round,
                ui.cleared
            );
            ui.need_field = true;
            ui.need_bar = true;
            ui.need_hud = true;
        }
        if game.phase != PH_OVER {
            ui.over_saved = false;
        }
        // демо: перезапуск наступного рівня
        if ui.demo && game.phase == PH_OVER && now >= ui.over_at + 2500 {
            if game.winner == SIDE_PLAYER && ui.level + 1 < LEVEL_COUNT {
                ui.level += 1;
            }
            start_game(&mut ui, &mut game, hw.rng.random());
        }

        if ui.want_exit {
            hw.save_best(SAVE_FILE, pack_save(&ui.to_saved()));
            println!("HEROES: вихід у GameLauncher (тач)");
            hw.exit_to_launcher();
        }
        if ui.want_save {
            ui.want_save = false;
            hw.save_best(SAVE_FILE, pack_save(&ui.to_saved()));
        }

        // ── Анімація вибору заклинання (іконка/підсвітка цілей)
        if ui.step_n == 0 && ui.spell_mode && now.wrapping_sub(last_anim_tick) >= 110 {
            last_anim_tick = now;
            ui.need_field = true;
            ui.need_bar = true;
        }

        // ── Кадр
        if ui.step_n > 0 {
            // анімація: ~30 fps
            if now.wrapping_sub(last_anim_tick) >= 33 {
                last_anim_tick = now;
                ui.need_field = true;
                ui.need_bar = true;
                render(&mut hw, &mut ui, &game, now);
            }
            ui.touched = false;
        } else if ui.need_full || ui.need_field || ui.need_hud || ui.need_bar || ui.touched {
            let t_frame = Instant::now();
            render(&mut hw, &mut ui, &game, now);
            let _ = elapsed_ms(t_frame);
            ui.touched = false;
        }

        hw.delay.delay_millis(2);
    }
}
