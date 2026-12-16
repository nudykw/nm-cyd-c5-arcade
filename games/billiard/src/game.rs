//! Логіка гри **BILLIARD** (більярд) — чистий `no_std` Rust, без `f32`/`f64`,
//! без алокатора й без залежностей від `esp-hal`.
//!
//! Світ — сукно столу в **міліпікселях** (`MP = 1000`): `288000 × 144000` (288×144 px,
//! рівно 2:1). Куля радіуса `R = 6000` (6 px). 1 тік фізики = 16 мс (60 Гц).
//!
//! Що є в моделі:
//! - фізика: підкрокове інтегрування, лінійне тертя кочення, пружні зіткнення
//!   куля–куля й куля–борт (борти з розривами під лузи), 6 луз із «воронкою»,
//!   запобіжник від нескінченного дрижання;
//! - удар: `Game::shoot(dir, power)` — чиста функція (тим самим користується і тач,
//!   і ШІ, і тести); математика сили з нормуванням на край екрана — `shot_from_drag`;
//! - 5 режимів: КЛАСИКА, 8-BALL, ПО ПОРЯДКУ, 61 ОЧКО (Rotation), ТРЕНУВАННЯ;
//! - суддя: перше касання, фол, серія, біток у лузі («куля в руці»), групи 8-BALL;
//! - ШІ (3 складності): аналітичні кандидати (ghost-точка × луза) + суха симуляція
//!   тим самим рушієм фізики, шум кута/сили; ним же грає `DEMO`.
//!
//! Файл тестується на хості:
//! ```text
//! rustc --edition 2024 --test src/game.rs -O -o /tmp/billiard_tests && /tmp/billiard_tests
//! ```

// ── Одиниці та розміри ───────────────────────────────────────────────────────

/// Міліпікселів в одному пікселі.
pub const MP: i32 = 1000;
/// Ширина/висота сукна (288×144 px = рівно 2:1).
pub const CLOTH_W: i32 = 288 * MP;
pub const CLOTH_H: i32 = 144 * MP;
/// Радіус кулі (6 px) і діаметр (12 px).
pub const BALL_R: i32 = 6 * MP;
pub const BALL_D: i32 = 2 * BALL_R;
/// Радіус намальованої лузи та відстань центра кулі до центра лузи, коли вона забита.
pub const POCKET_R: i32 = 9 * MP;
pub const POT_DIST: i32 = 10 * MP;
/// Півширина розриву в борту навколо луз (щоб куля могла зайти в лузу).
pub const GAP_CORNER: i32 = 14 * MP;
pub const GAP_MID: i32 = 13 * MP;
/// Позиція бітка на старті та центр піраміди.
pub const CUE_START_X: i32 = CLOTH_W / 4;
pub const CUE_START_Y: i32 = CLOTH_H / 2;
pub const RACK_X: i32 = CLOTH_W * 3 / 4;
const RACK_DX: i32 = 11_250;
const RACK_DY: i32 = 13_000;

/// Екран (для нормування сили удару).
pub const SCREEN_W: i32 = 320;
pub const SCREEN_H: i32 = 240;

pub const MAX_BALLS: usize = 16;
/// Індекс бітка в масиві куль.
pub const CUE: usize = 0;

/// Тік фізики.
pub const TICK_MS: u32 = 16;
pub const SUBSTEPS: i32 = 4;

/// Максимальна швидкість кулі (11 px/тік = 660 px/с) і мінімальна (0.6 px/тік).
pub const V_MAX: i32 = 11 * MP;
pub const V_MIN: i32 = 600;
/// Лінійне тертя кочення: 0.055 px/тік² у міліпікселях за тік².
pub const FRICTION: i32 = 30;
/// Поріг спокою (0.05 px/тік).
pub const STOP_V: i32 = 50;
/// Пружності (у тисячних): куля–куля 0.96, борт 0.78.
pub const E_BALL: i32 = 960;
pub const E_CUSHION: i32 = 780;

/// Види куль (для рендера).
pub const KIND_CUE: u8 = 0;
pub const KIND_SOLID: u8 = 1;
pub const KIND_STRIPE: u8 = 2;
pub const KIND_EIGHT: u8 = 3;

/// Фази ходу.
pub const PH_AIM: u8 = 0;
pub const PH_ROLLING: u8 = 1;
pub const PH_BANNER: u8 = 2;
pub const PH_BALL_IN_HAND: u8 = 3;
pub const PH_OVER: u8 = 4;

/// Банери (текст — у `banner_text`).
pub const BN_NONE: u8 = 0;
pub const BN_POT: u8 = 1;
pub const BN_MISS: u8 = 2;
pub const BN_FOUL: u8 = 3;
pub const BN_WIN1: u8 = 4;
pub const BN_WIN2: u8 = 5;
pub const BN_DRAW: u8 = 6;

/// 6 луз: 4 кути + 2 середини довгих бортів.
pub const POCKETS: [(i32, i32); 6] = [
    (0, 0),
    (CLOTH_W / 2, 0),
    (CLOTH_W, 0),
    (0, CLOTH_H),
    (CLOTH_W / 2, CLOTH_H),
    (CLOTH_W, CLOTH_H),
];

/// Крива сили `x^1.4`: `CURVE[k]` для `power = k/32` (0..1000).
pub const CURVE: [u16; 33] = [
    0, 8, 21, 36, 54, 74, 96, 119, 144, 169, 196, 224, 253, 283, 314, 346, 379, 412, 447, 482, 518,
    554, 592, 630, 668, 708, 748, 788, 829, 871, 914, 957, 1000,
];

/// Мертва зона тягнення (5 px) і мінімальний знаменник сили.
pub const DEAD_PX: i32 = 5;
pub const MIN_DENOM_PX: i32 = 1;

pub const NO_WINNER: u8 = 255;
pub const DRAW: u8 = 2;

// ── Дрібна математика (без f32) ──────────────────────────────────────────────

/// Цілочисельний `isqrt` для `u64` (Ньютон).
pub fn isqrt64(n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let mut x = 1u64 << ((64 - n.leading_zeros() + 1) / 2);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

#[inline]
pub fn isqrt32(n: u32) -> i32 {
    isqrt64(n as u64) as i32
}

#[inline]
fn div_round(v: i32, d: i32) -> i32 {
    (v + if v >= 0 { d / 2 } else { -(d / 2) }) / d
}

/// Поворот вектора на малий кут `ang` у Q16 радіанах (для шуму ШІ).
pub fn rotate_q16(vx: i32, vy: i32, ang_q16: i32) -> (i32, i32) {
    let a = ang_q16 as i64;
    let cos_q = 65536 - (a * a) / 131072;
    let sin_q = a;
    let x = (vx as i64 * cos_q - vy as i64 * sin_q) >> 16;
    let y = (vx as i64 * sin_q + vy as i64 * cos_q) >> 16;
    (x as i32, y as i32)
}

// ── Кулі ─────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    /// 0 — біток, 1..15 — номери.
    pub num: u8,
    pub potted: bool,
    /// 0..=4 — анімація падіння в лузу (для рендера).
    pub pot_anim: u8,
    /// Яка луза (індекс у `POCKETS`).
    pub pot_pocket: u8,
}

impl Ball {
    pub const EMPTY: Ball = Ball {
        x: 0,
        y: 0,
        vx: 0,
        vy: 0,
        num: 0,
        potted: true,
        pot_anim: 4,
        pot_pocket: 0,
    };

    #[inline]
    pub fn speed2(&self) -> i64 {
        (self.vx as i64) * (self.vx as i64) + (self.vy as i64) * (self.vy as i64)
    }
}

/// Вид кулі за номером (для рендера).
pub fn kind_of(num: u8) -> u8 {
    match num {
        0 => KIND_CUE,
        1..=7 => KIND_SOLID,
        8 => KIND_EIGHT,
        _ => KIND_STRIPE,
    }
}

// ── Режими ───────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Classic,
    EightBall,
    Ordered,
    Rotation,
    Practice,
}

impl Mode {
    pub const COUNT: usize = 5;

    pub fn from_index(i: usize) -> Self {
        match i % Self::COUNT {
            0 => Mode::Classic,
            1 => Mode::EightBall,
            2 => Mode::Ordered,
            3 => Mode::Rotation,
            _ => Mode::Practice,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Mode::Classic => 0,
            Mode::EightBall => 1,
            Mode::Ordered => 2,
            Mode::Rotation => 3,
            Mode::Practice => 4,
        }
    }

    pub fn next(self) -> Self {
        Self::from_index(self.index() + 1)
    }

    /// Коротка назва для HUD/шухляди (тільки ASCII — шрифти 1 bpp ASCII).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Classic => "CLASSIC",
            Mode::EightBall => "8-BALL",
            Mode::Ordered => "ORDER",
            Mode::Rotation => "ROTATION",
            Mode::Practice => "PRACTICE",
        }
    }

    /// Опис режиму одним рядком (для шухляди).
    pub fn hint(self) -> &'static str {
        match self {
            Mode::Classic => "MORE POTS WINS",
            Mode::EightBall => "SOLIDS VS STRIPES",
            Mode::Ordered => "LOWEST BALL FIRST",
            Mode::Rotation => "BALL N = N POINTS, 61",
            Mode::Practice => "POT ALL 15",
        }
    }

    /// Чи є в партії другий гравець (ТРЕНУВАННЯ — соло).
    pub fn two_sided(self) -> bool {
        !matches!(self, Mode::Practice)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shot {
    /// Номер кулі, яку першою зачепив біток (255 — жодної).
    pub first_hit: u8,
    /// Бітова маска забитих цього удару кольорових куль (біт `num - 1`).
    pub potted: u16,
    pub cue_potted: bool,
}

impl Shot {
    pub const fn new() -> Self {
        Self {
            first_hit: 255,
            potted: 0,
            cue_potted: false,
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Player {
    /// Кількість забитих куль (або очки в 61 ОЧКО).
    pub pots: u32,
    pub score: u32,
    /// 8-BALL: 0 — не визначено, 1 — суцільні (1..7), 2 — смугасті (9..15).
    pub group: u8,
}

// ── Гра ──────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub struct Game {
    pub balls: [Ball; MAX_BALLS],
    pub mode: Mode,
    /// 0 — два гравці за екраном, 1..3 — CPU (EASY/NORMAL/HARD) за другого.
    pub cpu: u8,
    pub pl: [Player; 2],
    pub turn: u8,
    pub phase: u8,
    /// Куди перейти після банера (`PH_AIM` або `PH_BALL_IN_HAND`).
    pub next_phase: u8,
    pub shot: Shot,
    /// Легальні перші касання на момент удару (маска за номерами).
    pub legal_at_shot: u16,
    pub shot_ticks: u32,
    pub tick_n: u32,
    pub banner: u8,
    pub banner_ttl: u16,
    /// 255 — нема, 0/1 — переможець, 2 — нічия.
    pub winner: u8,
    pub shots: u32,
    /// Серія ударів підряд із забитою кулею (для рекорду).
    pub streak: u32,
    pub max_streak: u32,
    pub table_open: bool,
    pub last_power: u8,
    pub rng: u32,
}

/// Розкладка піраміди: ряд за рядом (1, 2, 3, 4, 5), 8 — у центрі третього ряду.
const RACK: [u8; 15] = [1, 11, 5, 2, 8, 10, 9, 7, 14, 12, 6, 15, 13, 4, 3];

/// Швидкість удару для сили 0..100 (крива `x^1.4`).
pub fn speed_for_power(power: u8) -> i32 {
    let p = power.min(100);
    if p == 0 {
        return 0;
    }
    let idx = (p as usize * 32 + 50) / 100;
    V_MIN + ((V_MAX - V_MIN) as i64 * CURVE[idx] as i64 / 1000) as i32
}

/// Довжина променя від `(ax, ay)` у напрямку `(rx, ry)` до рамки екрана (у пікселях).
pub fn ray_to_screen_edge(ax: i32, ay: i32, rx: i32, ry: i32) -> i32 {
    let l2 = (rx as i64) * (rx as i64) + (ry as i64) * (ry as i64);
    if l2 == 0 {
        return 0;
    }
    let l = isqrt64(l2 as u64).max(1);
    let ux = rx as i64 * 65536 / l as i64;
    let uy = ry as i64 * 65536 / l as i64;
    let tx = if ux < 0 {
        ((ax as i64) << 32) / (-ux)
    } else if ux > 0 {
        (((SCREEN_W as i64 - 1 - ax as i64) << 32) / ux).max(0)
    } else {
        i64::MAX / 4
    };
    let ty = if uy < 0 {
        ((ay as i64) << 32) / (-uy)
    } else if uy > 0 {
        (((SCREEN_H as i64 - 1 - ay as i64) << 32) / uy).max(0)
    } else {
        i64::MAX / 4
    };
    let t = tx.min(ty).max(0);
    (t >> 16) as i32
}

/// Напрямок і сила з жесту «якір A → палець P» (екранні пікселі).
///
/// Напрямок удару = `A − P`, сила нормована на відстань від `A` уздовж `-d` до краю
/// екрана: `power = (L − DEAD) / (avail − DEAD)`. Оскільки палець не може вийти за
/// екран, `L ≤ avail` за побудовою → `power = 100` досягається рівно біля краю, де б
/// не була куля (у т.ч. куля біля правого краю і удар вліво: тягнемо вправо до краю).
pub fn shot_from_drag(ax: i32, ay: i32, px: i32, py: i32) -> ((i32, i32), u8) {
    let dx = ax - px;
    let dy = ay - py;
    let l2 = (dx as i64) * (dx as i64) + (dy as i64) * (dy as i64);
    if l2 == 0 {
        return ((0, 0), 0);
    }
    let l = isqrt64(l2 as u64) as i32;
    if l < DEAD_PX {
        return ((0, 0), 0);
    }
    let avail = ray_to_screen_edge(ax, ay, -dx, -dy);
    let denom = (avail - DEAD_PX).max(MIN_DENOM_PX);
    let numer = l - DEAD_PX;
    let power = ((numer as i64 * 100) / denom as i64).clamp(0, 100) as u8;
    ((dx, dy), power)
}

/// Текст банера в грі (тільки ASCII; картку «хто переміг» малює UI).
pub fn banner_text(b: u8) -> &'static str {
    match b {
        BN_POT => "POT!",
        BN_MISS => "MISS",
        BN_FOUL => "FOUL",
        BN_WIN1 => "P1 WINS",
        BN_WIN2 => "P2 WINS",
        BN_DRAW => "DRAW",
        _ => "",
    }
}

impl Game {
    pub fn new(mode: Mode, cpu: u8, rng: u32) -> Self {
        let mut g = Game {
            balls: [Ball::EMPTY; MAX_BALLS],
            mode,
            cpu,
            pl: [Player::default(); 2],
            turn: 0,
            phase: PH_AIM,
            next_phase: PH_AIM,
            shot: Shot::new(),
            legal_at_shot: 0,
            shot_ticks: 0,
            tick_n: 0,
            banner: BN_NONE,
            banner_ttl: 0,
            winner: NO_WINNER,
            shots: 0,
            streak: 0,
            max_streak: 0,
            table_open: true,
            last_power: 0,
            rng: if rng == 0 { 0x1234_5678 } else { rng },
        };
        g.rack();
        g
    }

    /// Нова партія в тому ж режимі/супернику.
    pub fn restart(&mut self) {
        let (mode, cpu, rng) = (self.mode, self.cpu, self.next_rng());
        *self = Game::new(mode, cpu, rng);
    }

    fn rack(&mut self) {
        self.balls = [Ball::EMPTY; MAX_BALLS];
        self.balls[CUE] = Ball {
            x: CUE_START_X,
            y: CUE_START_Y,
            vx: 0,
            vy: 0,
            num: 0,
            potted: false,
            pot_anim: 0,
            pot_pocket: 0,
        };
        let mut k = 0usize;
        for row in 0..5i32 {
            for i in 0..=row {
                let num = RACK[k];
                k += 1;
                let idx = num as usize;
                self.balls[idx] = Ball {
                    x: RACK_X + row * RACK_DX,
                    y: CUE_START_Y + (i * 2 - row) * (RACK_DY / 2),
                    vx: 0,
                    vy: 0,
                    num,
                    potted: false,
                    pot_anim: 0,
                    pot_pocket: 0,
                };
            }
        }
    }

    // ── rng ──────────────────────────────────────────────────────────────

    fn next_rng(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = if x == 0 { 0x9E37_79B9 } else { x };
        self.rng
    }

    // ── запити стану ─────────────────────────────────────────────────────

    /// Маска кольорових куль, що лишились на столі (біт `num - 1`).
    pub fn remaining_mask(&self) -> u16 {
        let mut m = 0u16;
        for k in 1..MAX_BALLS {
            let b = &self.balls[k];
            if !b.potted {
                m |= 1u16 << (b.num - 1);
            }
        }
        m
    }

    /// Найменший номер кулі, що лишилась (0 — усі забиті).
    pub fn lowest_remaining(&self) -> u8 {
        let m = self.remaining_mask();
        if m == 0 {
            0
        } else {
            (m.trailing_zeros() + 1) as u8
        }
    }

    /// Маска легальних перших касань для гравця, що зараз бʼє.
    pub fn legal_first_hit_mask(&self) -> u16 {
        let rem = self.remaining_mask();
        match self.mode {
            Mode::Classic | Mode::Practice => rem,
            Mode::Ordered | Mode::Rotation => {
                let low = self.lowest_remaining();
                if low == 0 {
                    0
                } else {
                    1u16 << (low - 1)
                }
            }
            Mode::EightBall => {
                let g = self.pl[self.turn as usize].group;
                if g == 0 {
                    let open = rem & !(1u16 << 7);
                    if open != 0 { open } else { rem }
                } else {
                    let own = if g == 1 { 0x7Fu16 } else { 0x7F00u16 };
                    let m = rem & own;
                    if m != 0 { m } else { 1u16 << 7 }
                }
            }
        }
    }

    /// Чи легальна перша ціль (для ретикула на екрані).
    pub fn is_legal_target(&self, num: u8) -> bool {
        if num == 0 || num > 15 {
            return false;
        }
        (self.legal_first_hit_mask() & (1u16 << (num - 1))) != 0
    }

    pub fn all_stopped(&self) -> bool {
        let mut any = false;
        for b in self.balls.iter() {
            if b.potted {
                continue;
            }
            any = true;
            if b.vx != 0 || b.vy != 0 {
                return false;
            }
        }
        let _ = any;
        true
    }

    pub fn colored_left(&self) -> u32 {
        self.remaining_mask().count_ones()
    }

    pub fn is_cpu(&self) -> bool {
        self.cpu > 0 && self.turn == 1
    }

    pub fn scores(&self) -> (u32, u32) {
        match self.mode {
            Mode::Rotation => (self.pl[0].score, self.pl[1].score),
            _ => (self.pl[0].pots, self.pl[1].pots),
        }
    }

    // ── постріл ──────────────────────────────────────────────────────────

    /// Удар: `dir` — не нормований вектор напрямку, `power` — 0..100.
    /// Повертає `false`, якщо зараз не можна бити.
    pub fn shoot(&mut self, dirx: i32, diry: i32, power: u8) -> bool {
        if self.phase != PH_AIM {
            return false;
        }
        self.apply_shot(dirx, diry, power)
    }

    fn apply_shot(&mut self, dirx: i32, diry: i32, power: u8) -> bool {
        let l2 = (dirx as i64) * (dirx as i64) + (diry as i64) * (diry as i64);
        if l2 == 0 {
            return false;
        }
        let l = isqrt64(l2 as u64).max(1);
        let ux = dirx as i64 * 65536 / l as i64;
        let uy = diry as i64 * 65536 / l as i64;
        let p = power.min(100);
        let v = speed_for_power(p);
        if v <= 0 {
            return false;
        }
        self.legal_at_shot = self.legal_first_hit_mask();
        let cue = &mut self.balls[CUE];
        cue.vx = ((ux * v as i64) >> 16) as i32;
        cue.vy = ((uy * v as i64) >> 16) as i32;
        self.shot = Shot::new();
        self.shot_ticks = 0;
        self.phase = PH_ROLLING;
        self.banner = BN_NONE;
        self.banner_ttl = 0;
        self.shots += 1;
        self.last_power = p;
        true
    }

    // ── тік ──────────────────────────────────────────────────────────────

    pub fn tick(&mut self) {
        self.tick_n = self.tick_n.wrapping_add(1);

        for b in self.balls.iter_mut() {
            if b.potted && b.pot_anim < 4 {
                b.pot_anim += 1;
            }
        }

        if self.banner_ttl > 0 {
            self.banner_ttl -= 1;
            if self.banner_ttl == 0 {
                self.banner = BN_NONE;
                if self.phase == PH_BANNER {
                    self.phase = self.next_phase;
                    if self.phase == PH_BALL_IN_HAND {
                        self.cue_to_default_spot();
                    }
                }
            }
        }

        if self.phase == PH_ROLLING {
            self.shot_ticks += 1;
            self.step_physics();
            if self.shot_ticks > 1250 {
                // запобіжник: 20 с руху — гасимо все
                for b in self.balls.iter_mut() {
                    if !b.potted {
                        b.vx = 0;
                        b.vy = 0;
                    }
                }
            }
            if self.all_stopped() {
                self.resolve_shot();
            }
        }
    }

    // ── фізика ───────────────────────────────────────────────────────────

    fn step_physics(&mut self) {
        let sub = SUBSTEPS;
        let a = if self.shot_ticks > 500 {
            FRICTION * 3
        } else {
            FRICTION
        };
        let dv = (a + sub - 1) / sub;
        for _ in 0..sub {
            for b in self.balls.iter_mut() {
                if b.potted {
                    continue;
                }
                b.x += div_round(b.vx, sub);
                b.y += div_round(b.vy, sub);
            }
            for i in 0..MAX_BALLS {
                if self.balls[i].potted {
                    continue;
                }
                self.handle_bounds(i);
            }
            for _pass in 0..2 {
                for i in 0..MAX_BALLS {
                    if self.balls[i].potted {
                        continue;
                    }
                    for j in (i + 1)..MAX_BALLS {
                        if self.balls[j].potted {
                            continue;
                        }
                        self.collide(i, j);
                    }
                }
            }
            for b in self.balls.iter_mut() {
                if b.potted {
                    continue;
                }
                let v2 = b.speed2();
                if v2 == 0 {
                    continue;
                }
                let v = isqrt64(v2 as u64) as i32;
                if v <= dv || v <= STOP_V {
                    b.vx = 0;
                    b.vy = 0;
                } else {
                    b.vx -= ((b.vx as i64 * dv as i64) / v as i64) as i32;
                    b.vy -= ((b.vy as i64 * dv as i64) / v as i64) as i32;
                }
            }
        }
    }

    fn handle_bounds(&mut self, i: usize) {
        let b = self.balls[i];
        let mut x = b.x;
        let mut y = b.y;
        let mut vx = b.vx;
        let mut vy = b.vy;

        // лузи: центр кулі в межах радіуса, а повільна куля в зоні отвору падає сама
        let spd2 = (vx as i64) * (vx as i64) + (vy as i64) * (vy as i64);
        let slow = spd2 < 250 * 250;
        let mut best_p = 255u8;
        let mut best_d2 = i64::MAX;
        for (k, &(px, py)) in POCKETS.iter().enumerate() {
            let dx = (x - px) as i64;
            let dy = (y - py) as i64;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best_p = k as u8;
            }
        }
        let pot_r = if slow {
            (POT_DIST + 4000) as i64
        } else {
            POT_DIST as i64
        };
        if best_p != 255 && best_d2 < pot_r * pot_r {
            self.pot_ball(i, best_p);
            return;
        }
        // жорсткий запобіжник: куля вийшла за лінію борту глибше радіуса лузи
        if x < -BALL_R || x > CLOTH_W + BALL_R || y < -BALL_R || y > CLOTH_H + BALL_R {
            let p = if best_p == 255 { 0 } else { best_p };
            self.pot_ball(i, p);
            return;
        }

        let left_corner_gap = y < GAP_CORNER || y > CLOTH_H - GAP_CORNER;
        if x < BALL_R && !left_corner_gap {
            x = BALL_R;
            if vx < 0 {
                vx = -((vx as i64 * E_CUSHION as i64) / 1000) as i32;
                vy = vy * 98 / 100;
            }
        }
        if x > CLOTH_W - BALL_R && !left_corner_gap {
            x = CLOTH_W - BALL_R;
            if vx > 0 {
                vx = -((vx as i64 * E_CUSHION as i64) / 1000) as i32;
                vy = vy * 98 / 100;
            }
        }
        let mid_gap = (x - CLOTH_W / 2).abs() < GAP_MID;
        let top_gap = x < GAP_CORNER || x > CLOTH_W - GAP_CORNER || mid_gap;
        if y < BALL_R && !top_gap {
            y = BALL_R;
            if vy < 0 {
                vy = -((vy as i64 * E_CUSHION as i64) / 1000) as i32;
                vx = vx * 98 / 100;
            }
        }
        if y > CLOTH_H - BALL_R && !top_gap {
            y = CLOTH_H - BALL_R;
            if vy > 0 {
                vy = -((vy as i64 * E_CUSHION as i64) / 1000) as i32;
                vx = vx * 98 / 100;
            }
        }

        let b = &mut self.balls[i];
        b.x = x;
        b.y = y;
        b.vx = vx;
        b.vy = vy;
    }

    fn collide(&mut self, i: usize, j: usize) {
        let bi = self.balls[i];
        let bj = self.balls[j];
        let dx = (bj.x - bi.x) as i64;
        let dy = (bj.y - bi.y) as i64;
        let d2 = dx * dx + dy * dy;
        let rr = BALL_D as i64;
        if d2 >= rr * rr {
            return;
        }
        let d = isqrt64(d2 as u64).max(1) as i64;
        let nx = dx * 65536 / d;
        let ny = dy * 65536 / d;

        if (i == CUE || j == CUE) && self.shot.first_hit == 255 {
            let other = if i == CUE { j } else { i };
            self.shot.first_hit = self.balls[other].num;
        }

        let overlap = (rr - d).max(0);
        let push = overlap / 2 + 1;
        let sx = (nx * push / 65536) as i32;
        let sy = (ny * push / 65536) as i32;
        self.balls[i].x -= sx;
        self.balls[i].y -= sy;
        self.balls[j].x += sx;
        self.balls[j].y += sy;

        let dvx = (bi.vx - bj.vx) as i64;
        let dvy = (bi.vy - bj.vy) as i64;
        let vn = (dvx * nx + dvy * ny) / 65536;
        if vn <= 0 {
            return;
        }
        let jimp = vn * (1000 + E_BALL as i64) / 2000;
        let ix = (jimp * nx / 65536) as i32;
        let iy = (jimp * ny / 65536) as i32;
        self.balls[i].vx -= ix;
        self.balls[i].vy -= iy;
        self.balls[j].vx += ix;
        self.balls[j].vy += iy;
    }

    fn pot_ball(&mut self, i: usize, pocket: u8) {
        let num = self.balls[i].num;
        let cue = i == CUE;
        let b = &mut self.balls[i];
        b.potted = true;
        b.pot_anim = 1;
        b.pot_pocket = pocket;
        b.vx = 0;
        b.vy = 0;
        if cue {
            self.shot.cue_potted = true;
        } else {
            self.shot.potted |= 1u16 << (num - 1);
        }
    }

    // ── суддя ────────────────────────────────────────────────────────────

    fn hit_ok(&self) -> bool {
        let first = self.shot.first_hit;
        first != 255 && (self.legal_at_shot & (1u16 << (first - 1))) != 0
    }

    pub fn shot_foul(&self) -> bool {
        self.shot.cue_potted || !self.hit_ok()
    }

    fn resolve_shot(&mut self) {
        let potted = self.shot.potted;
        let cue_potted = self.shot.cue_potted;
        let t = self.turn as usize;
        let foul = self.shot_foul();
        let pot_count = potted.count_ones();
        let mut continue_turn = false;
        let mut banner = BN_MISS;
        let mut over = false;

        match self.mode {
            Mode::Classic => {
                if foul {
                    banner = BN_FOUL;
                } else if pot_count > 0 {
                    self.pl[t].pots += pot_count;
                    self.pl[t].score += pot_count;
                    continue_turn = true;
                    banner = BN_POT;
                }
                if self.remaining_mask() == 0 {
                    let a = self.pl[0].pots;
                    let b = self.pl[1].pots;
                    let w = if a > b {
                        0
                    } else if b > a {
                        1
                    } else {
                        DRAW
                    };
                    over = true;
                    self.finish(w);
                }
            }
            Mode::Practice => {
                if !foul && pot_count > 0 {
                    self.pl[0].pots += pot_count;
                    self.pl[0].score += pot_count;
                    banner = BN_POT;
                } else if foul {
                    banner = BN_FOUL;
                }
                continue_turn = true;
                if self.remaining_mask() == 0 {
                    over = true;
                    self.finish(0);
                }
            }
            Mode::Ordered => {
                let target = if self.legal_at_shot != 0 {
                    self.legal_at_shot.trailing_zeros() + 1
                } else {
                    0
                };
                let target_potted = target > 0 && (potted & (1u16 << (target - 1))) != 0;
                if foul {
                    banner = BN_FOUL;
                } else if target_potted {
                    self.pl[t].pots += 1;
                    self.pl[t].score += 1;
                    continue_turn = true;
                    banner = BN_POT;
                } else if pot_count > 0 {
                    banner = BN_POT;
                }
                if self.remaining_mask() == 0 && !foul {
                    over = true;
                    if target_potted {
                        self.finish(self.turn);
                    } else {
                        self.finish(1 - self.turn);
                    }
                }
            }
            Mode::Rotation => {
                let target = if self.legal_at_shot != 0 {
                    self.legal_at_shot.trailing_zeros() + 1
                } else {
                    0
                };
                let target_potted = target > 0 && (potted & (1u16 << (target - 1))) != 0;
                if foul {
                    banner = BN_FOUL;
                } else {
                    let mut pts = 0u32;
                    for n in 1..=15u8 {
                        if (potted & (1u16 << (n - 1))) != 0 {
                            pts += n as u32;
                        }
                    }
                    if pts > 0 {
                        self.pl[t].score += pts;
                        self.pl[t].pots += pot_count;
                        banner = BN_POT;
                        continue_turn = true;
                    } else if target_potted {
                        banner = BN_POT;
                        continue_turn = true;
                    }
                }
                if !foul && self.pl[t].score >= 61 {
                    over = true;
                    self.finish(self.turn);
                } else if self.remaining_mask() == 0 {
                    let a = self.pl[0].score;
                    let b = self.pl[1].score;
                    let w = if a > b {
                        0
                    } else if b > a {
                        1
                    } else {
                        DRAW
                    };
                    over = true;
                    self.finish(w);
                }
            }
            Mode::EightBall => {
                let potted_solids = (potted & 0x7F).count_ones();
                let potted_stripes = ((potted >> 8) & 0x7F).count_ones();
                let potted_eight = (potted & (1u16 << 7)) != 0;
                if potted_eight {
                    let cleared_before = self.legal_at_shot == (1u16 << 7);
                    over = true;
                    if cleared_before && !foul {
                        self.finish(self.turn);
                    } else {
                        self.finish(1 - self.turn);
                    }
                } else if foul {
                    banner = BN_FOUL;
                } else {
                    if self.table_open && (potted_solids > 0 || potted_stripes > 0) {
                        if potted_solids != potted_stripes {
                            let grp = if potted_solids > potted_stripes { 1 } else { 2 };
                            self.pl[t].group = grp;
                            self.pl[1 - t].group = 3 - grp;
                            self.table_open = false;
                        }
                    }
                    let grp = self.pl[t].group;
                    let mine = if grp == 1 {
                        potted_solids
                    } else if grp == 2 {
                        potted_stripes
                    } else {
                        0
                    };
                    if mine > 0 {
                        self.pl[t].pots += mine;
                        self.pl[t].score += mine;
                        continue_turn = true;
                        banner = BN_POT;
                    } else if pot_count > 0 {
                        banner = BN_POT;
                    }
                }
            }
        }

        if !foul && pot_count > 0 {
            self.streak += 1;
            if self.streak > self.max_streak {
                self.max_streak = self.streak;
            }
        } else {
            self.streak = 0;
        }

        if over {
            return;
        }

        self.banner = banner;
        self.banner_ttl = 90;
        self.phase = PH_BANNER;
        if cue_potted {
            self.next_phase = PH_BALL_IN_HAND;
        } else {
            self.next_phase = PH_AIM;
        }
        if !continue_turn {
            self.turn ^= 1;
        }
    }

    fn finish(&mut self, winner: u8) {
        self.winner = winner;
        self.phase = PH_OVER;
        self.banner_ttl = 0;
        self.banner = BN_NONE;
    }

    // ── куля в руці ──────────────────────────────────────────────────────

    /// Поставити біток у точку (міліпікселі). Повертає `false`, якщо точка зайнята.
    pub fn place_cue(&mut self, x: i32, y: i32) -> bool {
        let x = x.clamp(BALL_R, CLOTH_W - BALL_R);
        let y = y.clamp(BALL_R, CLOTH_H - BALL_R);
        for (px, py) in POCKETS.iter() {
            let dx = (x - px) as i64;
            let dy = (y - py) as i64;
            if dx * dx + dy * dy < (POT_DIST + 5000) as i64 * (POT_DIST + 5000) as i64 {
                return false;
            }
        }
        for k in 1..MAX_BALLS {
            let b = &self.balls[k];
            if b.potted {
                continue;
            }
            let dx = (x - b.x) as i64;
            let dy = (y - b.y) as i64;
            let lim = (BALL_D + 1000) as i64;
            if dx * dx + dy * dy < lim * lim {
                return false;
            }
        }
        let cue = &mut self.balls[CUE];
        cue.x = x;
        cue.y = y;
        cue.vx = 0;
        cue.vy = 0;
        cue.potted = false;
        cue.pot_anim = 0;
        true
    }

    fn cue_to_default_spot(&mut self) {
        let mut tries = 0;
        while tries < 64 {
            let y = CUE_START_Y + (if tries % 2 == 0 { 1 } else { -1 }) * (tries as i32 / 2) * 8000;
            if self.place_cue(CUE_START_X, y) {
                return;
            }
            tries += 1;
        }
        let _ = self.place_cue(CUE_START_X, CUE_START_Y);
    }

    pub fn confirm_placement(&mut self) {
        if self.phase == PH_BALL_IN_HAND {
            self.phase = PH_AIM;
        }
    }

    // ── допоміжне для ШІ ─────────────────────────────────────────────────

    fn inside_cloth(&self, x: i32, y: i32) -> bool {
        x >= BALL_R && x <= CLOTH_W - BALL_R && y >= BALL_R && y <= CLOTH_H - BALL_R
    }

    /// Чи вільний відрізок `(x0,y0)..(x1,y1)` від інших куль (біти `ignore` — індекси).
    fn path_clear(&self, x0: i32, y0: i32, x1: i32, y1: i32, ignore: u32) -> bool {
        let dx = (x1 - x0) as i64;
        let dy = (y1 - y0) as i64;
        let len2 = dx * dx + dy * dy;
        if len2 == 0 {
            return true;
        }
        let lim = (BALL_D + 1000) as i64;
        for k in 0..MAX_BALLS {
            if (ignore >> k) & 1 != 0 {
                continue;
            }
            let b = &self.balls[k];
            if b.potted {
                continue;
            }
            let t = (((b.x - x0) as i64 * dx + (b.y - y0) as i64 * dy) * 1024) / len2;
            let tc = t.clamp(0, 1024);
            let px = x0 as i64 + dx * tc / 1024;
            let py = y0 as i64 + dy * tc / 1024;
            let ex = b.x as i64 - px;
            let ey = b.y as i64 - py;
            if ex * ex + ey * ey < lim * lim {
                return false;
            }
        }
        true
    }

    /// Суха симуляція удару: оцінка для ШІ.
    fn sim_outcome(&self, dirx: i32, diry: i32, power: u8) -> i64 {
        let mut g = *self;
        if !g.apply_shot(dirx, diry, power) {
            return i64::MIN / 2;
        }
        let mut ticks = 0;
        while g.phase == PH_ROLLING && ticks < 420 {
            g.tick();
            ticks += 1;
        }
        let foul = g.shot_foul();
        let potted = g.shot.potted;
        let mut score: i64 = 0;
        if foul {
            score -= 4000;
        }
        let mut value = 0i64;
        for n in 1..=15u8 {
            if (potted & (1u16 << (n - 1))) != 0 {
                value += match self.mode {
                    Mode::Rotation => n as i64 * 10,
                    _ => 100,
                };
            }
        }
        if self.mode == Mode::EightBall && (potted & (1u16 << 7)) != 0 {
            if g.legal_at_shot == (1u16 << 7) && !foul {
                score += 50_000;
            } else {
                score -= 50_000;
            }
        }
        if self.mode == Mode::Ordered {
            let target = if g.legal_at_shot != 0 {
                g.legal_at_shot.trailing_zeros() + 1
            } else {
                0
            };
            if target > 0 && (potted & (1u16 << (target - 1))) != 0 {
                score += 800;
            }
        }
        score += value;
        // позиційний бонус: біток подалі від борту
        let cue = g.balls[CUE];
        if !cue.potted {
            let cx = cue.x.min(CLOTH_W - cue.x);
            let cy = cue.y.min(CLOTH_H - cue.y);
            score += (cx.min(cy) / 4000) as i64;
        }
        // штраф за «куля в лузі» понад фол
        if cue.potted {
            score -= 2000;
        }
        score
    }

    // ── ШІ ───────────────────────────────────────────────────────────────

    /// Складніший («легальний» для будь-якого режиму) удар — виконує ШІ.
    pub fn ai_take_shot(&mut self) {
        if self.phase != PH_AIM {
            return;
        }
        let (dir, power) = self.ai_plan();
        let _ = self.apply_shot(dir.0, dir.1, power);
    }

    fn ai_plan(&mut self) -> ((i32, i32), u8) {
        let diff = self.cpu.clamp(1, 3);
        let legal = self.legal_first_hit_mask();
        let cue = self.balls[CUE];

        // EASY: інколи просто безпечний прямий удар по легальній кулі
        if diff == 1 && (self.next_rng() % 10) < 3 {
            let (d, p) = self.ai_direct_shot(legal, 35);
            return self.add_noise(d, p, diff);
        }

        // 1) аналітичні кандидати: ціль × 6 луз
        let mut cands: [(i64, i32, i32); 96] = [(0, 0, 0); 96];
        let mut n = 0usize;
        for t in 1..MAX_BALLS {
            let b = self.balls[t];
            if b.potted {
                continue;
            }
            if (legal & (1u16 << (b.num - 1))) == 0 {
                continue;
            }
            for (pi, &(px, py)) in POCKETS.iter().enumerate() {
                let _ = pi;
                let tpx = (px - b.x) as i64;
                let tpy = (py - b.y) as i64;
                let td2 = tpx * tpx + tpy * tpy;
                if td2 == 0 {
                    continue;
                }
                let td = isqrt64(td2 as u64).max(1) as i64;
                let ux = tpx * 65536 / td;
                let uy = tpy * 65536 / td;
                let gx = b.x - ((ux * BALL_D as i64) >> 16) as i32;
                let gy = b.y - ((uy * BALL_D as i64) >> 16) as i32;
                if !self.inside_cloth(gx, gy) {
                    continue;
                }
                let dx = (gx - cue.x) as i64;
                let dy = (gy - cue.y) as i64;
                let dd2 = dx * dx + dy * dy;
                if dd2 == 0 {
                    continue;
                }
                let dd = isqrt64(dd2 as u64).max(1) as i64;
                let ax = dx * 65536 / dd;
                let ay = dy * 65536 / dd;
                let cos_cut = (ax * ux + ay * uy) / 65536;
                if cos_cut < 12000 {
                    continue;
                }
                let ign_cue = (1u32 << CUE) | (1u32 << t);
                if !self.path_clear(cue.x, cue.y, gx, gy, ign_cue) {
                    continue;
                }
                if !self.path_clear(b.x, b.y, px, py, ign_cue) {
                    continue;
                }
                let score = cos_cut * 100 - (dd / 1000) * 3 - (td / 1000);
                if n < cands.len() {
                    cands[n] = (score, ax as i32, ay as i32);
                    n += 1;
                }
            }
        }
        // сортування за спаданням (вибіркою — елементів мало)
        for i in 0..n {
            let mut best = i;
            for j in (i + 1)..n {
                if cands[j].0 > cands[best].0 {
                    best = j;
                }
            }
            cands.swap(i, best);
        }

        // 2) суха симуляція найкращих кандидатів
        let mut best_score = i64::MIN;
        let mut best_dir = (0, 0);
        let mut best_power = 70u8;
        let powers: [u8; 2] = [65, 100];
        let take = n.min(5);
        for k in 0..take {
            for &p in powers.iter() {
                let sc = self.sim_outcome(cands[k].1, cands[k].2, p);
                if sc > best_score {
                    best_score = sc;
                    best_dir = (cands[k].1, cands[k].2);
                    best_power = p;
                }
            }
        }

        // 3) немає чистого удару — «сейфті»: прямий удар у легальну кулю
        if n == 0 {
            let (d, p) = self.ai_direct_shot(legal, 35);
            return self.add_noise(d, p, diff);
        }

        self.add_noise(best_dir, best_power, diff)
    }

    fn ai_direct_shot(&mut self, legal: u16, power: u8) -> ((i32, i32), u8) {
        let cue = self.balls[CUE];
        let mut best_t = 0usize;
        let mut best_d2 = i64::MAX;
        for t in 1..MAX_BALLS {
            let b = self.balls[t];
            if b.potted || (legal & (1u16 << (b.num - 1))) == 0 {
                continue;
            }
            let dx = (b.x - cue.x) as i64;
            let dy = (b.y - cue.y) as i64;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best_t = t;
            }
        }
        if best_t == 0 {
            let a = (self.next_rng() % 628) as i32;
            return ((60_000, a - 314), power);
        }
        let b = self.balls[best_t];
        ((b.x - cue.x, b.y - cue.y), power)
    }

    fn add_noise(&mut self, dir: (i32, i32), power: u8, diff: u8) -> ((i32, i32), u8) {
        let (arange, prange) = match diff {
            1 => (1030i32, 20i32), // EASY: ±9°, ±20%
            2 => (458, 10),        // NORMAL: ±4°, ±10%
            _ => (172, 4),         // HARD: ±1.5°, ±4%
        };
        let r1 = self.next_rng();
        let ang = (r1 % (2 * arange as u32 + 1)) as i32 - arange;
        let r2 = self.next_rng();
        let pn = (r2 % (2 * prange as u32 + 1)) as i32 - prange;
        let p = (power as i32 + pn).clamp(12, 100) as u8;
        (rotate_q16(dir.0, dir.1, ang), p)
    }

    // ── самотест на старті (як у bastion) ───────────────────────────────

    /// Швидкий самотест інваріантів при завантаженні (повертає (запущено, провалено)).
    pub fn selftest() -> (u32, u32) {
        let mut run = 0u32;
        let mut failed = 0u32;

        // 1) піраміда не перетинається і в межах сукна
        run += 1;
        {
            let g = Game::new(Mode::Classic, 0, 1);
            let mut ok = true;
            for a in 0..MAX_BALLS {
                for b in (a + 1)..MAX_BALLS {
                    let dx = (g.balls[b].x - g.balls[a].x) as i64;
                    let dy = (g.balls[b].y - g.balls[a].y) as i64;
                    if dx * dx + dy * dy < (BALL_D as i64) * (BALL_D as i64) {
                        ok = false;
                    }
                }
            }
            for a in 0..MAX_BALLS {
                let b = &g.balls[a];
                if !g.inside_cloth(b.x, b.y) {
                    ok = false;
                }
            }
            if !ok {
                failed += 1;
            }
        }

        // 2) крива сили: 0 → 0, 100 → V_MAX
        run += 1;
        if speed_for_power(0) != 0 || speed_for_power(100) != V_MAX {
            failed += 1;
        }

        // 3) нормування сили на край: повна сила біля краю в «робочий» бік
        run += 1;
        {
            let ((dx, _dy), p) = shot_from_drag(300, 120, 319, 120);
            if p != 100 || dx >= 0 {
                failed += 1;
            }
        }

        // 4) прямий удар у лузу доходить до неї
        run += 1;
        {
            let mut g = Game::new(Mode::Classic, 0, 2);
            for b in g.balls.iter_mut() {
                b.potted = true;
            }
            g.balls[CUE].potted = false;
            g.balls[1].potted = false;
            g.balls[1].x = 30 * MP;
            g.balls[1].y = 10 * MP;
            g.balls[CUE].x = 60 * MP;
            g.balls[CUE].y = 20 * MP;
            let ok = g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70);
            let mut ticks = 0;
            while g.phase == PH_ROLLING && ticks < 400 {
                g.tick();
                ticks += 1;
            }
            if !ok || (g.shot.potted & 1) == 0 {
                failed += 1;
            }
        }

        (run, failed)
    }
}

// ── Тести (хост) ─────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_table() -> Game {
        let mut g = Game::new(Mode::Classic, 0, 7);
        for b in g.balls.iter_mut() {
            b.potted = true;
            b.pot_anim = 4;
        }
        g.balls[CUE].potted = false;
        g.balls[CUE].pot_anim = 0;
        g.phase = PH_AIM;
        g.shots = 0;
        g
    }

    fn place(g: &mut Game, num: u8, x_px: i32, y_px: i32) {
        let b = &mut g.balls[num as usize];
        b.x = x_px * MP;
        b.y = y_px * MP;
        b.vx = 0;
        b.vy = 0;
        b.potted = false;
        b.pot_anim = 0;
        b.num = num;
    }

    fn run_until_stop(g: &mut Game, max_ticks: u32) -> u32 {
        let mut t = 0;
        while g.phase == PH_ROLLING && t < max_ticks {
            g.tick();
            t += 1;
        }
        t
    }

    #[test]
    fn isqrt_is_correct() {
        assert_eq!(isqrt64(0), 0);
        assert_eq!(isqrt64(1), 1);
        assert_eq!(isqrt64(3), 1);
        assert_eq!(isqrt64(4), 2);
        assert_eq!(isqrt64(1_000_000), 1000);
        let n: u64 = 8_294_400_000_000; // 288000² — проверка, что не переполняется
        assert_eq!(isqrt64(n), 2_880_000);
        for v in [2u64, 10, 99, 12345, 1 << 40, (1 << 50) + 7] {
            let r = isqrt64(v) as u128;
            assert!(r * r <= v as u128);
            assert!((r + 1) * (r + 1) > v as u128);
        }
    }

    #[test]
    fn constants_sane() {
        assert_eq!(CLOTH_W, 288_000);
        assert_eq!(CLOTH_H, 144_000);
        assert_eq!(BALL_D, 12_000);
        assert!(V_MIN < V_MAX);
        assert_eq!(POCKETS.len(), 6);
    }

    #[test]
    fn rack_no_overlap_and_inside() {
        let g = Game::new(Mode::Classic, 0, 42);
        for a in 0..MAX_BALLS {
            let ba = &g.balls[a];
            assert!(!ba.potted);
            assert!(g.inside_cloth(ba.x, ba.y), "куля {a} поза сукном");
            for b in (a + 1)..MAX_BALLS {
                let dx = (g.balls[b].x - ba.x) as i64;
                let dy = (g.balls[b].y - ba.y) as i64;
                assert!(
                    dx * dx + dy * dy >= (BALL_D as i64) * (BALL_D as i64),
                    "кулі {a} і {b} перетинаються"
                );
            }
        }
        // усі номери 1..15 на місці
        for n in 1..=15u8 {
            assert_eq!(g.balls[n as usize].num, n);
            assert!(!g.balls[n as usize].potted);
        }
    }

    #[test]
    fn speed_curve_monotonic() {
        assert_eq!(speed_for_power(0), 0);
        assert_eq!(speed_for_power(100), V_MAX);
        let mut prev = 0;
        for p in 1..=100u8 {
            let v = speed_for_power(p);
            assert!(v >= prev, "curve must be monotonic at {p}");
            assert!(v <= V_MAX);
            prev = v;
        }
        // нижче 50% — точний контроль (частка швидкості менша за частку сили)
        assert!(speed_for_power(50) < (V_MAX as i64 * 50 / 100) as i32);
    }

    #[test]
    fn power_normalisation_reaches_full_at_edge() {
        // куля біля правого краю: тягнемо вправо до краю — удар уліво на повну силу
        let ((dx, dy), p) = shot_from_drag(300, 120, 319, 120);
        assert!(dx < 0 && dy == 0, "удар має бути вліво");
        assert_eq!(p, 100, "біля краю повна сила досяжна");

        // куля в центрі: тягнемо вліво до краю
        let ((dx, _), p) = shot_from_drag(160, 120, 0, 120);
        assert!(dx > 0);
        assert_eq!(p, 100);

        // та ж куля, тягнемо на півдороги — приблизно половина
        let ((_, _), p) = shot_from_drag(160, 120, 80, 120);
        assert!((45..=52).contains(&p), "power={p}");

        // палець на якорі — сили немає
        let (_, p) = shot_from_drag(160, 120, 160, 120);
        assert_eq!(p, 0);
        // менше мертвої зони — теж
        let (_, p) = shot_from_drag(160, 120, 157, 120);
        assert_eq!(p, 0);

        // будь-який кут: повний протяг до краю дає 100
        for (ax, ay, px, py) in [
            (160, 120, 160, 0),
            (160, 120, 160, 239),
            (160, 120, 0, 120),
            (10, 10, 0, 0),
            (310, 230, 319, 239),
            (8, 120, 0, 120),
            (300, 5, 319, 0),
        ] {
            let (_, p) = shot_from_drag(ax, ay, px, py);
            assert_eq!(p, 100, "anchor=({ax},{ay}) finger=({px},{py})");
        }
    }

    #[test]
    fn shot_direction_is_anchor_minus_finger() {
        let ((dx, dy), _) = shot_from_drag(200, 100, 150, 100);
        assert!(dx > 0 && dy == 0, "тягнеш вліво — бʼєш вправо");
        let ((dx, dy), _) = shot_from_drag(200, 100, 200, 160);
        assert!(dx == 0 && dy < 0, "тягнеш вниз — бʼєш вгору");
    }

    #[test]
    fn straight_pot_each_pocket() {
        for (pi, &(px, py)) in POCKETS.iter().enumerate() {
            let mut g = empty_table();
            // ціль — на 30 px від лузи в бік центра столу
            let cx = CLOTH_W / 2;
            let cy = CLOTH_H / 2;
            let ddx = (cx - px) as i64;
            let ddy = (cy - py) as i64;
            let dd = isqrt64((ddx * ddx + ddy * ddy) as u64).max(1) as i64;
            let ux = ddx * 65536 / dd;
            let uy = ddy * 65536 / dd;
            let bx = px + ((ux * 30 * MP as i64) >> 16) as i32;
            let by = py + ((uy * 30 * MP as i64) >> 16) as i32;
            place(&mut g, 1, bx / MP, by / MP);
            g.balls[1].x = bx;
            g.balls[1].y = by;
            // біток — ще на 30 px далі по тій же лінії
            let qx = px + ((ux * 60 * MP as i64) >> 16) as i32;
            let qy = py + ((uy * 60 * MP as i64) >> 16) as i32;
            assert!(g.place_cue(qx, qy), "луза {pi}: біток не ставиться");
            let dir = (bx - qx, by - qy);
            assert!(g.shoot(dir.0, dir.1, 70));
            run_until_stop(&mut g, 400);
            assert!(
                g.balls[1].potted,
                "луза {pi}: куля не забита (x={} y={})",
                g.balls[1].x,
                g.balls[1].y
            );
        }
    }

    #[test]
    fn no_tunnel_head_on() {
        let mut g = empty_table();
        place(&mut g, 1, 100, 72);
        // біток за 12.5 px від кулі, швидкість максимальна
        g.balls[CUE].x = 100 * MP - (BALL_D + 500);
        g.balls[CUE].y = 72 * MP;
        g.phase = PH_ROLLING;
        g.shot = Shot::new();
        g.legal_at_shot = 0x7FFF;
        g.shot_ticks = 0;
        g.balls[CUE].vx = V_MAX;
        g.balls[CUE].vy = 0;
        run_until_stop(&mut g, 400);
        assert!(g.balls[1].x > 100 * MP, "ціль має покотитись вперед");
        assert_eq!(g.shot.first_hit, 1);
    }

    #[test]
    fn momentum_conserved_in_ball_collision() {
        let mut g = empty_table();
        place(&mut g, 1, 100, 72);
        g.balls[CUE].x = 100 * MP - BALL_D - 400;
        g.balls[CUE].y = 72 * MP;
        g.phase = PH_ROLLING;
        g.shot = Shot::new();
        g.legal_at_shot = 0x7FFF;
        g.shot_ticks = 0;
        g.balls[CUE].vx = 5000;
        let p0: i64 = 5000;
        let mut sum = 0i64;
        let mut t = 0;
        while g.phase == PH_ROLLING && t < 20 {
            g.tick();
            t += 1;
            if g.shot.first_hit == 1 {
                sum = g.balls[CUE].vx as i64 + g.balls[1].vx as i64;
                break;
            }
        }
        assert_eq!(g.shot.first_hit, 1);
        // з точністю до тертя за 1 тік
        assert!((sum - p0).abs() < 600, "sum={sum} p0={p0}");
    }

    #[test]
    fn bounds_forever_random_breaks() {
        for seed in 1..=40u32 {
            let mut g = Game::new(Mode::Classic, 0, seed * 7919 + 13);
            let r = g.next_rng();
            let ang = (r % 628) as i32 - 314;
            let dir = ((60_000 * 1000) as i64, (ang as i64) * 20);
            let _ = g.shoot(dir.0 as i32, dir.1 as i32, 100);
            run_until_stop(&mut g, 1300);
            assert_eq!(g.phase, PH_BANNER, "seed {seed}: хід не завершився");
            for b in g.balls.iter() {
                if b.potted {
                    continue;
                }
                assert!(
                    b.x >= -BALL_R && b.x <= CLOTH_W + BALL_R && b.y >= -BALL_R && b.y <= CLOTH_H + BALL_R,
                    "seed {seed}: куля {} вилетіла ({},{})",
                    b.num,
                    b.x,
                    b.y
                );
                let v = isqrt64(b.speed2() as u64) as i32;
                assert!(v <= V_MAX, "seed {seed}: швидкість {v} > V_MAX");
            }
        }
    }

    #[test]
    fn break_settles_in_reasonable_time() {
        let mut g = Game::new(Mode::Classic, 0, 12345);
        // біток — у піраміду
        let apex = g.balls[1];
        assert!(g.shoot(apex.x - CUE_START_X, apex.y - CUE_START_Y, 100));
        let t = run_until_stop(&mut g, 1250);
        assert!(t < 1000, "розбиття занадто довге: {t} тіків");
        // жодна пара куль не перетинається після зупинки
        for a in 0..MAX_BALLS {
            for b in (a + 1)..MAX_BALLS {
                if g.balls[a].potted || g.balls[b].potted {
                    continue;
                }
                let dx = (g.balls[b].x - g.balls[a].x) as i64;
                let dy = (g.balls[b].y - g.balls[a].y) as i64;
                assert!(
                    dx * dx + dy * dy >= (BALL_D as i64 - 2) * (BALL_D as i64 - 2),
                    "кулі {} і {} перетнулись",
                    g.balls[a].num,
                    g.balls[b].num
                );
            }
        }
    }

    #[test]
    fn glide_realism() {
        // біток один: удар power=100 котиться стіл і спиняється за 3..6 с
        let mut g = empty_table();
        g.balls[CUE].x = 20 * MP;
        g.balls[CUE].y = 72 * MP;
        assert!(g.shoot(1000, 0, 100));
        let mut path = 0i64;
        let mut t = 0u32;
        let mut px = g.balls[CUE].x;
        let mut py = g.balls[CUE].y;
        while g.phase == PH_ROLLING && t < 1250 {
            g.tick();
            t += 1;
            let nx = g.balls[CUE].x;
            let ny = g.balls[CUE].y;
            path += ((nx - px) as i64).abs() + ((ny - py) as i64).abs();
            px = nx;
            py = ny;
        }
        let dist = (path / MP as i64) / 2;
        assert!(t > 150 && t < 420, "час кочення {t} тіків");
        assert!(dist > 400, "шлях {dist} px — має бути з кілька довжин столу");
    }

    #[test]
    fn classic_turn_continuation_and_switch() {
        let mut g = empty_table();
        place(&mut g, 1, 30, 10);
        place(&mut g, 2, 250, 130);
        g.place_cue(60 * MP, 20 * MP);
        // забиваємо 1 → хід лишається в гравця 0
        assert!(g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70));
        run_until_stop(&mut g, 400);
        assert_eq!(g.pl[0].pots, 1);
        assert_eq!(g.turn, 0);
        assert!(g.phase == PH_BANNER);
        // після банера — знову приціл
        let mut t = 0;
        while g.phase == PH_BANNER && t < 200 {
            g.tick();
            t += 1;
        }
        assert_eq!(g.phase, PH_AIM);

        // тепер промах: біток у порожнечу, повз кулю 2
        g.place_cue(100 * MP, 120 * MP);
        assert!(g.shoot(1000, 0, 35));
        run_until_stop(&mut g, 600);
        assert_eq!(g.shot.potted, 0);
        assert_eq!(g.shot.first_hit, 255);
        assert_eq!(g.turn, 1, "промах передає хід");
    }

    #[test]
    fn foul_when_nothing_hit() {
        let mut g = empty_table();
        place(&mut g, 1, 250, 120);
        g.place_cue(60 * MP, 72 * MP);
        assert!(g.shoot(-1000, 0, 40)); // у порожнечу, нікого не зачепили
        run_until_stop(&mut g, 600);
        assert_eq!(g.shot.first_hit, 255);
        assert!(g.shot_foul());
        assert_eq!(g.turn, 1);
    }

    #[test]
    fn cue_potted_gives_ball_in_hand() {
        let mut g = empty_table();
        place(&mut g, 1, 250, 120);
        // біток біля лузи і бʼємо прямо в неї
        g.place_cue(60 * MP, 20 * MP);
        place(&mut g, 2, 30, 10);
        let _ = g.shoot(60 * MP - 30 * MP, 20 * MP - 10 * MP, 0); // нуль — не бʼє
        // ставимо біток на лінію луза (0,0)-біток
        g.balls[CUE].x = 30 * MP;
        g.balls[CUE].y = 10 * MP;
        g.balls[2].x = 100 * MP;
        g.balls[2].y = 100 * MP;
        place(&mut g, 2, 100, 100);
        assert!(g.shoot(-30, -10, 80));
        run_until_stop(&mut g, 600);
        assert!(g.shot.cue_potted);
        assert_eq!(g.turn, 1);
        let mut t = 0;
        while g.phase == PH_BANNER && t < 200 {
            g.tick();
            t += 1;
        }
        assert_eq!(g.phase, PH_BALL_IN_HAND);
        assert!(!g.balls[CUE].potted);
        assert!(g.place_cue(72 * MP, 72 * MP));
        g.confirm_placement();
        assert_eq!(g.phase, PH_AIM);
    }

    #[test]
    fn eight_ball_group_and_early_eight_loses() {
        let mut g = Game::new(Mode::EightBall, 0, 5);
        for b in g.balls.iter_mut() {
            b.potted = true;
            b.pot_anim = 4;
        }
        g.balls[CUE].potted = false;
        g.balls[CUE].pot_anim = 0;
        g.phase = PH_AIM;
        g.turn = 0;
        g.table_open = true;
        place(&mut g, 1, 30, 10);
        place(&mut g, 9, 250, 130);
        place(&mut g, 8, 140, 130);
        g.place_cue(60 * MP, 20 * MP);
        // забиваємо 1 → гравець 0 отримує суцільні
        assert!(g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70));
        run_until_stop(&mut g, 400);
        assert_eq!(g.pl[0].group, 1);
        assert_eq!(g.pl[1].group, 2);
        assert!(!g.table_open);
        assert_eq!(g.turn, 0);

        // тепер 0 бʼє по 8 (своя група ще не закінчена) → програш
        let mut t = 0;
        while g.phase == PH_BANNER && t < 200 {
            g.tick();
            t += 1;
        }
        assert_eq!(g.phase, PH_AIM);
        // біток має пряму лінію на 8 від лузи? ставимо біток так, щоб 8 упала
        g.balls[CUE].x = 140 * MP;
        g.balls[CUE].y = 100 * MP;
        g.balls[8].x = 140 * MP;
        g.balls[8].y = 138 * MP;
        assert!(g.shoot(0, 100, 60));
        run_until_stop(&mut g, 400);
        assert_eq!(g.phase, PH_OVER);
        assert_eq!(g.winner, 1, "рання 8 = поразка того, хто бив");
    }

    #[test]
    fn ordered_requires_lowest_first() {
        let mut g = Game::new(Mode::Ordered, 0, 9);
        for b in g.balls.iter_mut() {
            b.potted = true;
            b.pot_anim = 4;
        }
        g.balls[CUE].potted = false;
        g.balls[CUE].pot_anim = 0;
        g.phase = PH_AIM;
        place(&mut g, 1, 30, 10);
        place(&mut g, 2, 30, 130);
        place(&mut g, 3, 250, 130);
        g.place_cue(60 * MP, 20 * MP);
        // бʼємо в 2 (не найменший) → фол
        assert!(g.shoot(30 * MP - 60 * MP, 130 * MP - 20 * MP, 60));
        run_until_stop(&mut g, 400);
        assert_eq!(g.shot.first_hit, 2);
        assert!(g.shot_foul());
        assert_eq!(g.turn, 1);
        let mut t = 0;
        while g.phase == PH_BANNER && t < 200 {
            g.tick();
            t += 1;
        }
        assert_eq!(g.phase, PH_AIM);

        // гравець 1 бʼє в 1 → легально, далі ціль 2
        g.turn = 0;
        g.place_cue(60 * MP, 20 * MP);
        assert!(g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70));
        run_until_stop(&mut g, 400);
        assert!(!g.shot_foul());
        assert!(g.balls[1].potted);
        assert_eq!(g.turn, 0, "забив ціль — хід продовжується");
        let mut t = 0;
        while g.phase == PH_BANNER && t < 200 {
            g.tick();
            t += 1;
        }
        assert_eq!(g.phase, PH_AIM);
        assert_eq!(g.lowest_remaining(), 2);
    }

    #[test]
    fn rotation_scores_ball_numbers() {
        let mut g = Game::new(Mode::Rotation, 0, 11);
        for b in g.balls.iter_mut() {
            b.potted = true;
            b.pot_anim = 4;
        }
        g.balls[CUE].potted = false;
        g.balls[CUE].pot_anim = 0;
        g.phase = PH_AIM;
        place(&mut g, 5, 30, 10);
        place(&mut g, 9, 250, 130);
        g.place_cue(60 * MP, 20 * MP);
        assert!(g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70));
        run_until_stop(&mut g, 400);
        assert_eq!(g.pl[0].score, 5);
        assert_eq!(g.turn, 0);
    }

    #[test]
    fn ai_pots_open_ball() {
        for diff in 2..=3u8 {
            let mut g = empty_table();
            place(&mut g, 3, 30, 10);
            g.place_cue(60 * MP, 20 * MP);
            g.cpu = diff;
            g.turn = 1;
            g.phase = PH_AIM;
            g.ai_take_shot();
            run_until_stop(&mut g, 400);
            assert!(
                g.balls[3].potted,
                "CPU diff={diff} не забив просту кулю (first={}, foul={})",
                g.shot.first_hit,
                g.shot_foul()
            );
        }
    }

    #[test]
    fn ai_plays_legally_and_pots() {
        let mut g = Game::new(Mode::Classic, 3, 2024);
        g.cpu = 3;
        let mut fouls = 0;
        let mut pots = 0u32;
        let mut shots = 0;
        for _ in 0..24 {
            // чекаємо приціл
            let mut t = 0;
            while g.phase != PH_AIM && g.phase != PH_OVER && t < 400 {
                g.tick();
                t += 1;
            }
            if g.phase == PH_OVER {
                break;
            }
            g.ai_take_shot();
            run_until_stop(&mut g, 1250);
            shots += 1;
            if g.shot_foul() {
                fouls += 1;
            }
            pots += g.shot.potted.count_ones();
        }
        assert!(shots >= 20, "мало ударів: {shots}");
        assert!(pots >= 3, "ШІ майже нічого не забив: {pots}");
        assert!(fouls * 3 <= shots + 3, "ШІ надто часто фолить: {fouls}/{shots}");
    }

    #[test]
    fn practice_finishes_with_record() {
        let mut g = empty_table();
        g.mode = Mode::Practice;
        place(&mut g, 1, 30, 10);
        g.place_cue(60 * MP, 20 * MP);
        assert!(g.shoot(30 * MP - 60 * MP, 10 * MP - 20 * MP, 70));
        run_until_stop(&mut g, 400);
        assert_eq!(g.pl[0].pots, 1);
        assert_eq!(g.phase, PH_OVER);
        assert_eq!(g.winner, 0);
    }

    #[test]
    fn selftest_passes() {
        let (run, failed) = Game::selftest();
        assert!(run >= 4);
        assert_eq!(failed, 0);
    }
}
