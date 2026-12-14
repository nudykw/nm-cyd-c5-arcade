//! `BASTION` — класичний tower defense зі звивистим шляхом (ізометричний псевдо-3D).
//!
//! Це **чиста логіка**: без `std`, `alloc` і `esp-hal`, тому файл компілюється
//! звичайним `rustc --test` на хості (`tools/test-host.sh`).
//!
//! Модель світу:
//! - карта 9×9 клітинок; кожна клітинка — центри в **міліклітинках** (`PM = 1000`),
//!   координата `(col, row)` відповідає точці `(col*1000, row*1000)`;
//! - звивистий шлях із 10 опорних точок (37 клітинок завдовжки) проходить від лівого
//!   краю (ряд 1) до правого нижнього кута (ряд 8); будувати можна лише на 45 вільних
//!   клітинках;
//! - 4 вежі (стрілецька, гармата, крижаний шпиль, тесла) з 3 рівнями прокачки;
//! - 4 види ворогів (гоблін, бігун, громила, бос) та 15 хвиль;
//! - 1 ресурс — **золото**: старт 160, нагорода за вбивства, бонус за ранній виклик хвилі;
//! - життя — 20; ворог, що дійшов до кінця шляху, забирає `leak` життів;
//! - 1 тік = 50 мс (20 Гц), RNG — детермінований xorshift32 (сід із `Board::rng`);
//! - уся математика цілочисельна (без `f32`), бо в RV32IMAC немає FPU.

#![allow(dead_code)]

// ── Геометрія ────────────────────────────────────────────────────────────────

/// Сторона ігрової сітки.
pub const GRID: i32 = 9;
/// Усього клітинок на карті.
pub const CELLS: usize = (GRID * GRID) as usize;

/// Один тік симуляції, мс.
pub const TICK_MS: u32 = 50;
/// Тіків за секунду.
pub const TICKS_PER_SEC: u32 = 20;

/// Міліклітинок в одній клітинці (одиниці позицій у логіці).
pub const PM: i32 = 1000;

/// Опорні точки шляху в міліклітинках (перша й остання — за межами сітки).
pub const PATH_N: usize = 10;
pub const PATH_WP: [(i32, i32); PATH_N] = [
    (-1000, 1000),
    (6000, 1000),
    (6000, 3000),
    (1000, 3000),
    (1000, 5000),
    (7000, 5000),
    (7000, 7000),
    (2000, 7000),
    (2000, 8000),
    (9000, 8000),
];

#[derive(Clone, Copy)]
pub struct Waypoint {
    pub x: i32,
    pub y: i32,
    /// Пройдений шлях від початку, міліклітинок.
    pub d: i32,
}

const fn build_path() -> [Waypoint; PATH_N] {
    let mut wps = [Waypoint { x: 0, y: 0, d: 0 }; PATH_N];
    let mut i = 0usize;
    let mut d = 0i32;
    while i < PATH_N {
        wps[i].x = PATH_WP[i].0;
        wps[i].y = PATH_WP[i].1;
        wps[i].d = d;
        if i + 1 < PATH_N {
            let dx = PATH_WP[i + 1].0 - PATH_WP[i].0;
            let dy = PATH_WP[i + 1].1 - PATH_WP[i].1;
            d += if dx < 0 { -dx } else { dx } + if dy < 0 { -dy } else { dy };
        }
        i += 1;
    }
    wps
}

/// Шлях із накопиченими відстанями.
pub static PATH: [Waypoint; PATH_N] = build_path();
/// Повна довжина шляху, міліклітинок (37 клітинок).
pub const PATH_LEN: i32 = 37_000;

/// Позиція на шляху за пройденою відстанню (міліклітинки).
pub fn pos_at_path(dist: i32) -> (i32, i32) {
    if dist <= 0 {
        return (PATH[0].x, PATH[0].y);
    }
    let mut i = 0usize;
    while i + 1 < PATH_N {
        let a = PATH[i];
        let b = PATH[i + 1];
        if dist <= b.d {
            let seg = b.d - a.d;
            if seg <= 0 {
                return (b.x, b.y);
            }
            let t = dist - a.d;
            return (a.x + (b.x - a.x) * t / seg, a.y + (b.y - a.y) * t / seg);
        }
        i += 1;
    }
    let last = PATH[PATH_N - 1];
    (last.x, last.y)
}

/// Чи лежить клітинка `(col,row)` на шляху (вороги ходять лише ним).
pub fn tile_on_path(col: i32, row: i32) -> bool {
    if col < 0 || col >= GRID || row < 0 || row >= GRID {
        return false;
    }
    let x = col * PM;
    let y = row * PM;
    let mut i = 0usize;
    while i + 1 < PATH_N {
        let (x1, y1) = PATH_WP[i];
        let (x2, y2) = PATH_WP[i + 1];
        if x1 == x2 {
            if x == x1 && y >= y1.min(y2) && y <= y1.max(y2) {
                return true;
            }
        } else if y1 == y2 && y == y1 && x >= x1.min(x2) && x <= x1.max(x2) {
            return true;
        }
        i += 1;
    }
    false
}

// ── Економіка й стан партії ──────────────────────────────────────────────────

pub const START_GOLD: u32 = 160;
pub const START_LIVES: u16 = 20;
pub const WAVES: u16 = 15;
/// Скільки тіків триває підготовка перед першою хвилею (20 с).
pub const FIRST_PREP_TICKS: u16 = 400;
/// Скільки тіків між хвилями (15 с).
pub const PREP_TICKS: u16 = 300;
/// Скільки тіків діє сповільнення від крижаного шпиля.
pub const SLOW_TICKS: u16 = 60;

pub const OVER_NONE: u8 = 0;
pub const OVER_WIN: u8 = 1;
pub const OVER_LOSE: u8 = 2;

pub const MAX_ENEMIES: usize = 48;
pub const MAX_TOWERS: usize = 32;
pub const MAX_PROJS: usize = 48;
pub const MAX_FX: usize = 48;

// ── Вороги ───────────────────────────────────────────────────────────────────

pub const E_GRUNT: u8 = 0;
pub const E_RUNNER: u8 = 1;
pub const E_BRUTE: u8 = 2;
pub const E_BOSS: u8 = 3;
pub const ENEMY_KINDS: usize = 4;

pub struct EnemyStats {
    pub hp: u32,
    /// Швидкість, міліклітинок за тік.
    pub speed: i32,
    pub reward: u16,
    /// Скільки життів забирає прорив.
    pub leak: u16,
}

pub const fn enemy_stats(kind: u8) -> EnemyStats {
    match kind {
        E_RUNNER => EnemyStats { hp: 34, speed: 34, reward: 10, leak: 1 },
        E_BRUTE => EnemyStats { hp: 190, speed: 12, reward: 22, leak: 2 },
        E_BOSS => EnemyStats { hp: 850, speed: 10, reward: 100, leak: 5 },
        _ => EnemyStats { hp: 55, speed: 16, reward: 8, leak: 1 },
    }
}

#[derive(Clone, Copy)]
pub struct Enemy {
    pub alive: bool,
    pub kind: u8,
    pub hp: u32,
    pub max_hp: u32,
    /// Пройдений шлях, міліклітинок.
    pub dist: i32,
    /// Поточна позиція у світі (міліклітинки).
    pub x: i32,
    pub y: i32,
    /// Сповільнення, тіків.
    pub slow_t: u16,
    /// Сила сповільнення, %.
    pub slow_pct: u8,
    /// Спалах від попадання, тіків.
    pub flash: u8,
    /// Фаза кроку (анімація) — збільшується щотіку.
    pub anim: u8,
}

impl Enemy {
    pub const EMPTY: Self = Self {
        alive: false,
        kind: 0,
        hp: 0,
        max_hp: 0,
        dist: 0,
        x: 0,
        y: 0,
        slow_t: 0,
        slow_pct: 0,
        flash: 0,
        anim: 0,
    };
}

// ── Вежі ─────────────────────────────────────────────────────────────────────

pub const T_ARROW: u8 = 0;
pub const T_CANNON: u8 = 1;
pub const T_FROST: u8 = 2;
pub const T_TESLA: u8 = 3;
pub const TOWER_KINDS: usize = 4;
pub const MAX_LEVEL: u8 = 3;

pub struct TowerStats {
    /// Ціна будівництва (рівень 1).
    pub cost: u16,
    pub dmg: [u32; 3],
    /// Радіус ураження, міліклітинок.
    pub range: [i32; 3],
    /// Період між пострілами, тіків.
    pub period: [u16; 3],
    /// Радіус вибуху гармати (для решти — 0).
    pub splash: i32,
    /// Базове сповільнення крижаного шпиля, % (для решти — 0).
    pub slow: u8,
    /// Скільки цілей ланцюгом у тесли (для решти — 0).
    pub chain: u8,
}

pub const TOWER_STATS: [TowerStats; TOWER_KINDS] = [
    // стрілецька вежа
    TowerStats {
        cost: 60,
        dmg: [16, 26, 40],
        range: [2400, 2700, 3000],
        period: [12, 10, 8],
        splash: 0,
        slow: 0,
        chain: 0,
    },
    // гармата
    TowerStats {
        cost: 110,
        dmg: [40, 75, 120],
        range: [2100, 2300, 2500],
        period: [30, 27, 24],
        splash: 900,
        slow: 0,
        chain: 0,
    },
    // крижаний шпиль
    TowerStats {
        cost: 90,
        dmg: [8, 14, 22],
        range: [1900, 2200, 2500],
        period: [24, 22, 20],
        splash: 0,
        slow: 35,
        chain: 0,
    },
    // тесла
    TowerStats {
        cost: 150,
        dmg: [34, 55, 85],
        range: [2700, 3000, 3300],
        period: [20, 17, 14],
        splash: 0,
        slow: 0,
        chain: 2,
    },
];

/// Ціна прокачки: `[рівень 1→2, рівень 2→3]`.
pub const UPGRADE_COST: [[u16; 2]; TOWER_KINDS] = [
    [50, 90],
    [100, 160],
    [80, 120],
    [130, 200],
];

/// Радіус стрибка ланцюга тесли, міліклітинок.
pub const CHAIN_RANGE: i32 = 1500;

#[inline]
fn lvl_index(level: u8) -> usize {
    let l = if level < 1 {
        1
    } else if level > MAX_LEVEL {
        MAX_LEVEL
    } else {
        level
    };
    (l - 1) as usize
}

#[inline]
pub fn tower_build_cost(kind: u8) -> u16 {
    TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize].cost
}

#[inline]
pub fn tower_dmg(kind: u8, level: u8) -> u32 {
    TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize].dmg[lvl_index(level)]
}

#[inline]
pub fn tower_range(kind: u8, level: u8) -> i32 {
    TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize].range[lvl_index(level)]
}

#[inline]
pub fn tower_period(kind: u8, level: u8) -> u16 {
    TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize].period[lvl_index(level)]
}

#[inline]
pub fn tower_splash(kind: u8, level: u8) -> i32 {
    let st = &TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize];
    if st.splash > 0 {
        st.splash + (lvl_index(level) as i32) * 100
    } else {
        0
    }
}

#[inline]
pub fn tower_slow(kind: u8, level: u8) -> u8 {
    let st = &TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize];
    if st.slow > 0 {
        st.slow + (lvl_index(level) as u8) * 10
    } else {
        0
    }
}

#[inline]
pub fn tower_chain(kind: u8, level: u8) -> u8 {
    let st = &TOWER_STATS[kind.min((TOWER_KINDS - 1) as u8) as usize];
    if st.chain > 0 {
        st.chain + (lvl_index(level) as u8)
    } else {
        0
    }
}

/// Ціна наступної прокачки вежі рівня `level` (0, якщо вже максимум).
pub fn tower_upgrade_cost(kind: u8, level: u8) -> u16 {
    if level >= MAX_LEVEL {
        return 0;
    }
    let k = kind.min((TOWER_KINDS - 1) as u8) as usize;
    UPGRADE_COST[k][(level.max(1) - 1) as usize]
}

#[derive(Clone, Copy)]
pub struct Tower {
    pub alive: bool,
    pub kind: u8,
    pub col: u8,
    pub row: u8,
    /// 1..=3.
    pub level: u8,
    /// Скільки золота вкладено (для продажу).
    pub spent: u16,
    /// Тіків до наступного пострілу.
    pub cd: u16,
    /// Індекс цілі, яку вежа останнім часом атакувала (-1 — немає).
    pub target: i16,
    /// Остання точка прицілу (для рендера), міліклітинки.
    pub aim_x: i32,
    pub aim_y: i32,
    pub aim_set: bool,
    /// Спалах пострілу, тіків.
    pub flash: u8,
    /// Лічильник для анімації.
    pub pulse: u8,
}

impl Tower {
    pub const EMPTY: Self = Self {
        alive: false,
        kind: 0,
        col: 0,
        row: 0,
        level: 1,
        spent: 0,
        cd: 0,
        target: -1,
        aim_x: 0,
        aim_y: 0,
        aim_set: false,
        flash: 0,
        pulse: 0,
    };
}

// ── Снаряди та ефекти ────────────────────────────────────────────────────────

pub const PROJ_ARROW: u8 = 0;
pub const PROJ_CANNON: u8 = 1;

#[derive(Clone, Copy)]
pub struct Proj {
    pub alive: bool,
    pub kind: u8,
    pub x: i32,
    pub y: i32,
    /// Точка прицілу (оновлюється для самонавідних), міліклітинки.
    pub tx: i32,
    pub ty: i32,
    /// Індекс цілі (-1 — без наведення).
    pub target: i16,
    pub dmg: u32,
    pub splash: i32,
    /// Швидкість, міліклітинок за тік.
    pub speed: i32,
}

impl Proj {
    pub const EMPTY: Self = Self {
        alive: false,
        kind: 0,
        x: 0,
        y: 0,
        tx: 0,
        ty: 0,
        target: -1,
        dmg: 0,
        splash: 0,
        speed: 0,
    };
}

pub const FX_BOOM: u8 = 0;
pub const FX_FROST: u8 = 1;
pub const FX_SPARK: u8 = 2;
pub const FX_COIN: u8 = 3;
pub const FX_ARC: u8 = 4;
pub const FX_MUZZLE: u8 = 5;

#[derive(Clone, Copy)]
pub struct Fx {
    pub alive: bool,
    pub kind: u8,
    /// Позиція у світі (міліклітинки).
    pub x: i32,
    pub y: i32,
    /// Друга точка (для блискавки).
    pub x2: i32,
    pub y2: i32,
    pub ttl: u8,
    pub ttl_max: u8,
    /// Радіус вибуху/імпульсу, міліклітинок.
    pub radius: i32,
    pub seed: u16,
}

impl Fx {
    pub const EMPTY: Self = Self {
        alive: false,
        kind: 0,
        x: 0,
        y: 0,
        x2: 0,
        y2: 0,
        ttl: 0,
        ttl_max: 0,
        radius: 0,
        seed: 0,
    };

    pub fn boom(x: i32, y: i32, radius: i32) -> Self {
        Self {
            alive: true,
            kind: FX_BOOM,
            x,
            y,
            x2: 0,
            y2: 0,
            ttl: 14,
            ttl_max: 14,
            radius,
            seed: 0,
        }
    }

    pub fn frost(x: i32, y: i32, radius: i32) -> Self {
        Self {
            alive: true,
            kind: FX_FROST,
            x,
            y,
            x2: 0,
            y2: 0,
            ttl: 12,
            ttl_max: 12,
            radius,
            seed: 0,
        }
    }

    pub fn spark(x: i32, y: i32) -> Self {
        Self {
            alive: true,
            kind: FX_SPARK,
            x,
            y,
            x2: 0,
            y2: 0,
            ttl: 6,
            ttl_max: 6,
            radius: 0,
            seed: 0,
        }
    }

    pub fn coin(x: i32, y: i32) -> Self {
        Self {
            alive: true,
            kind: FX_COIN,
            x,
            y,
            x2: 0,
            y2: 0,
            ttl: 14,
            ttl_max: 14,
            radius: 0,
            seed: 0,
        }
    }

    pub fn arc(x: i32, y: i32, x2: i32, y2: i32, seed: u16) -> Self {
        Self {
            alive: true,
            kind: FX_ARC,
            x,
            y,
            x2,
            y2,
            ttl: 5,
            ttl_max: 5,
            radius: 0,
            seed,
        }
    }

    pub fn muzzle(x: i32, y: i32) -> Self {
        Self {
            alive: true,
            kind: FX_MUZZLE,
            x,
            y,
            x2: 0,
            y2: 0,
            ttl: 4,
            ttl_max: 4,
            radius: 0,
            seed: 0,
        }
    }
}

// ── Хвилі ────────────────────────────────────────────────────────────────────

/// Кількість ворогів у хвилі `w` (1..=WAVES).
pub fn wave_count(w: u16) -> u16 {
    if w == 0 {
        0
    } else {
        5 + w + w / 2
    }
}

/// Скільки босів у хвилі (кожна п'ята).
pub fn wave_bosses(w: u16) -> u16 {
    if w >= 5 && w % 5 == 0 {
        w / 5
    } else {
        0
    }
}

/// Вид ворога `idx` у хвилі `w` (детерміновано, без RNG).
pub fn wave_kind(w: u16, idx: u16, count: u16) -> u8 {
    let bosses = wave_bosses(w);
    if bosses > 0 && idx + bosses >= count {
        return E_BOSS;
    }
    if w >= 4 && idx % 5 == 4 {
        E_BRUTE
    } else if w >= 2 && idx % 3 == 1 {
        E_RUNNER
    } else {
        E_GRUNT
    }
}

/// Множник HP ворогів хвилі, %.
pub fn wave_hp_pct(w: u16) -> u32 {
    100 + 25 * w.saturating_sub(1) as u32
}

/// Інтервал між появами ворогів у хвилі, тіків.
pub fn wave_spawn_interval(w: u16) -> u16 {
    34u16.saturating_sub(w).max(16)
}

/// Бонус золота за достроковий виклик наступної хвилі.
pub fn wave_early_bonus(w: u16) -> u16 {
    4 + w * 2
}

// ── Дрібна математика ────────────────────────────────────────────────────────

/// Цілочисельний квадратний корінь (без FPU).
pub fn isqrt(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = 1u64 << ((64 - n.leading_zeros() + 1) / 2);
    loop {
        let y = (x + n / x) >> 1;
        if y >= x {
            return x;
        }
        x = y;
    }
}

// ── Гра ──────────────────────────────────────────────────────────────────────

pub struct Game {
    /// Які клітинки зайняті шляхом (не можна будувати).
    pub path_tile: [bool; CELLS],
    /// 0 — вільно, інакше індекс вежі + 1.
    pub tower_at: [u8; CELLS],
    pub gold: u32,
    pub lives: u16,
    /// Номер поточної (або останньої запущеної) хвилі, 0 до першої.
    pub wave: u16,
    pub score: u32,
    pub kills: u32,
    pub tick_n: u32,
    pub over: u8,
    /// Тіків до наступної хвилі (0 — запускати зараз, коли попередня довипустилась).
    pub next_wave_t: u16,
    /// Скільки ворогів поточної хвилі ще не з'явилось.
    pub spawn_left: u16,
    pub spawn_t: u16,
    pub spawn_idx: u16,
    pub spawn_count: u16,
    pub enemies: [Enemy; MAX_ENEMIES],
    pub towers: [Tower; MAX_TOWERS],
    pub projs: [Proj; MAX_PROJS],
    pub fx: [Fx; MAX_FX],
    rng_state: u32,
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let mut path_tile = [false; CELLS];
        for row in 0..GRID {
            for col in 0..GRID {
                path_tile[(row * GRID + col) as usize] = tile_on_path(col, row);
            }
        }
        Self {
            path_tile,
            tower_at: [0; CELLS],
            gold: START_GOLD,
            lives: START_LIVES,
            wave: 0,
            score: 0,
            kills: 0,
            tick_n: 0,
            over: OVER_NONE,
            next_wave_t: FIRST_PREP_TICKS,
            spawn_left: 0,
            spawn_t: 0,
            spawn_idx: 0,
            spawn_count: 0,
            enemies: [Enemy::EMPTY; MAX_ENEMIES],
            towers: [Tower::EMPTY; MAX_TOWERS],
            projs: [Proj::EMPTY; MAX_PROJS],
            fx: [Fx::EMPTY; MAX_FX],
            rng_state: seed | 1,
        }
    }

    /// Детермінований xorshift32.
    pub fn rng(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        x
    }

    #[inline]
    pub fn cell_index(col: i32, row: i32) -> Option<usize> {
        if col < 0 || col >= GRID || row < 0 || row >= GRID {
            None
        } else {
            Some((row * GRID + col) as usize)
        }
    }

    /// Чи можна будувати на клітинці (у межах, не шлях, без вежі).
    pub fn is_buildable(&self, col: i32, row: i32) -> bool {
        match Self::cell_index(col, row) {
            Some(i) => !self.path_tile[i] && self.tower_at[i] == 0,
            None => false,
        }
    }

    /// Індекс вежі на клітинці.
    pub fn tower_at_cell(&self, col: i32, row: i32) -> Option<usize> {
        let i = Self::cell_index(col, row)?;
        let t = self.tower_at[i];
        if t == 0 {
            None
        } else {
            Some((t - 1) as usize)
        }
    }

    /// Будує вежу; повертає `true`, якщо вдалося.
    pub fn place_tower(&mut self, col: i32, row: i32, kind: u8) -> bool {
        if self.over != OVER_NONE || kind as usize >= TOWER_KINDS || !self.is_buildable(col, row) {
            return false;
        }
        let cost = tower_build_cost(kind) as u32;
        if self.gold < cost {
            return false;
        }
        let slot = match self.towers.iter().position(|t| !t.alive) {
            Some(s) => s,
            None => return false,
        };
        self.gold -= cost;
        self.towers[slot] = Tower {
            alive: true,
            kind,
            col: col as u8,
            row: row as u8,
            level: 1,
            spent: cost as u16,
            cd: 0,
            target: -1,
            aim_x: col * PM,
            aim_y: row * PM,
            aim_set: false,
            flash: 0,
            pulse: 0,
        };
        let ci = (row * GRID + col) as usize;
        self.tower_at[ci] = (slot + 1) as u8;
        true
    }

    /// Ціна прокачки вежі `idx` (0 — максимум або немає вежі).
    pub fn upgrade_cost(&self, idx: usize) -> u16 {
        if idx >= MAX_TOWERS || !self.towers[idx].alive {
            return 0;
        }
        let t = &self.towers[idx];
        tower_upgrade_cost(t.kind, t.level)
    }

    pub fn upgrade_tower(&mut self, idx: usize) -> bool {
        if self.over != OVER_NONE || idx >= MAX_TOWERS || !self.towers[idx].alive {
            return false;
        }
        let kind = self.towers[idx].kind;
        let level = self.towers[idx].level;
        let cost = tower_upgrade_cost(kind, level);
        if cost == 0 || self.gold < cost as u32 {
            return false;
        }
        self.gold -= cost as u32;
        let t = &mut self.towers[idx];
        t.level += 1;
        t.spent += cost;
        t.flash = 4;
        true
    }

    /// Скільки золота дадуть за продаж вежі (70 % вкладеного).
    pub fn sell_value(&self, idx: usize) -> u32 {
        if idx >= MAX_TOWERS || !self.towers[idx].alive {
            return 0;
        }
        (self.towers[idx].spent as u32 * 70) / 100
    }

    pub fn sell_tower(&mut self, idx: usize) -> bool {
        if self.over != OVER_NONE || idx >= MAX_TOWERS || !self.towers[idx].alive {
            return false;
        }
        let val = self.sell_value(idx);
        let col = self.towers[idx].col as i32;
        let row = self.towers[idx].row as i32;
        if let Some(ci) = Self::cell_index(col, row) {
            self.tower_at[ci] = 0;
        }
        self.towers[idx] = Tower::EMPTY;
        self.gold += val;
        true
    }

    pub fn alive_enemies(&self) -> usize {
        self.enemies.iter().filter(|e| e.alive).count()
    }

    pub fn towers_alive(&self) -> usize {
        self.towers.iter().filter(|t| t.alive).count()
    }

    /// Чи можна зараз достроково викликати наступну хвилю.
    pub fn can_call_next(&self) -> bool {
        self.over == OVER_NONE && self.wave < WAVES && self.spawn_left == 0
    }

    /// Достроково викликає наступну хвилю (з бонусом, якщо таймер ще йшов).
    pub fn call_next_wave(&mut self) -> bool {
        if !self.can_call_next() {
            return false;
        }
        if self.next_wave_t > 0 {
            let bonus = wave_early_bonus(self.wave) as u32;
            self.gold += bonus;
            self.score += bonus * 5;
        }
        self.next_wave_t = 0;
        self.launch_next_wave();
        true
    }

    fn launch_next_wave(&mut self) {
        if self.wave >= WAVES {
            return;
        }
        self.wave += 1;
        let count = wave_count(self.wave);
        self.spawn_count = count;
        self.spawn_left = count;
        self.spawn_idx = 0;
        self.spawn_t = 0;
        self.next_wave_t = PREP_TICKS;
    }

    /// Створює ворога заданого виду (з масштабуванням HP за поточною хвилею).
    pub fn spawn_enemy(&mut self, kind: u8) -> bool {
        if kind as usize >= ENEMY_KINDS {
            return false;
        }
        let slot = match self.enemies.iter().position(|e| !e.alive) {
            Some(s) => s,
            None => return false,
        };
        let st = enemy_stats(kind);
        let w = if self.wave == 0 { 1 } else { self.wave };
        let hp = st.hp * wave_hp_pct(w) / 100;
        let (x, y) = pos_at_path(0);
        self.enemies[slot] = Enemy {
            alive: true,
            kind,
            hp,
            max_hp: hp,
            dist: 0,
            x,
            y,
            slow_t: 0,
            slow_pct: 0,
            flash: 0,
            anim: 0,
        };
        true
    }

    fn spawn_proj(&mut self, p: Proj) {
        if let Some(slot) = self.projs.iter().position(|x| !x.alive) {
            self.projs[slot] = p;
        }
    }

    fn spawn_fx(&mut self, fx: Fx) {
        if let Some(slot) = self.fx.iter().position(|f| !f.alive) {
            self.fx[slot] = fx;
        }
    }

    /// Наносить шкоду ворогу (і нагороджує за вбивство).
    pub fn hit_enemy(&mut self, ei: usize, dmg: u32) {
        if ei >= MAX_ENEMIES || !self.enemies[ei].alive {
            return;
        }
        let e = &mut self.enemies[ei];
        e.hp = e.hp.saturating_sub(dmg);
        e.flash = 3;
        if e.hp > 0 {
            return;
        }
        let kind = e.kind;
        let x = e.x;
        let y = e.y;
        e.alive = false;
        let st = enemy_stats(kind);
        self.kills += 1;
        self.gold += st.reward as u32;
        self.score += st.reward as u32 * 10;
        self.spawn_fx(Fx::coin(x, y));
    }

    /// Один тік симуляції (50 мс).
    pub fn tick(&mut self) {
        if self.over != OVER_NONE {
            return;
        }
        self.tick_n = self.tick_n.wrapping_add(1);

        // ── Хвилі: таймер і поява ворогів
        if self.wave < WAVES {
            if self.next_wave_t > 0 {
                self.next_wave_t -= 1;
            }
            if self.next_wave_t == 0 && self.spawn_left == 0 {
                self.launch_next_wave();
            }
        }
        if self.spawn_left > 0 {
            if self.spawn_t > 0 {
                self.spawn_t -= 1;
            }
            if self.spawn_t == 0 {
                let kind = wave_kind(self.wave, self.spawn_idx, self.spawn_count);
                if self.spawn_enemy(kind) {
                    self.spawn_left -= 1;
                    self.spawn_idx += 1;
                    self.spawn_t = wave_spawn_interval(self.wave);
                } else {
                    self.spawn_t = 4;
                }
            }
        }

        // ── Вороги: рух, сповільнення, прорив
        let mut leaked = 0u16;
        for e in self.enemies.iter_mut() {
            if !e.alive {
                continue;
            }
            if e.slow_t > 0 {
                e.slow_t -= 1;
                if e.slow_t == 0 {
                    e.slow_pct = 0;
                }
            }
            if e.flash > 0 {
                e.flash -= 1;
            }
            let st = enemy_stats(e.kind);
            let mut sp = st.speed;
            if e.slow_t > 0 {
                sp = sp * (100 - e.slow_pct as i32) / 100;
                if sp < 4 {
                    sp = 4;
                }
            }
            e.dist += sp;
            e.anim = e.anim.wrapping_add(1);
            if e.dist >= PATH_LEN {
                e.alive = false;
                leaked = leaked.saturating_add(st.leak);
            } else {
                let (x, y) = pos_at_path(e.dist);
                e.x = x;
                e.y = y;
            }
        }
        if leaked > 0 {
            self.lives = self.lives.saturating_sub(leaked);
            if self.lives == 0 {
                self.over = OVER_LOSE;
                return;
            }
        }

        // ── Вежі
        for ti in 0..MAX_TOWERS {
            if !self.towers[ti].alive {
                continue;
            }
            if self.towers[ti].flash > 0 {
                self.towers[ti].flash -= 1;
            }
            self.towers[ti].pulse = self.towers[ti].pulse.wrapping_add(1);
            if self.towers[ti].cd > 0 {
                self.towers[ti].cd -= 1;
                continue;
            }
            let kind = self.towers[ti].kind;
            let level = self.towers[ti].level;
            let tx = self.towers[ti].col as i32 * PM;
            let ty = self.towers[ti].row as i32 * PM;
            let range = tower_range(kind, level);
            let range2 = range * range;

            // ціль — ворог у радіусі, що найдалі пройшов шляхом
            let mut best: Option<usize> = None;
            let mut best_dist = -1;
            for ei in 0..MAX_ENEMIES {
                let e = &self.enemies[ei];
                if !e.alive {
                    continue;
                }
                let dx = e.x - tx;
                let dy = e.y - ty;
                if dx * dx + dy * dy <= range2 && e.dist > best_dist {
                    best_dist = e.dist;
                    best = Some(ei);
                }
            }
            let target = match best {
                Some(t) => t,
                None => continue,
            };

            self.towers[ti].cd = tower_period(kind, level);
            self.towers[ti].flash = 3;
            self.towers[ti].target = target as i16;
            let ex = self.enemies[target].x;
            let ey = self.enemies[target].y;
            self.towers[ti].aim_x = ex;
            self.towers[ti].aim_y = ey;
            self.towers[ti].aim_set = true;

            match kind {
                T_ARROW => {
                    let dmg = tower_dmg(kind, level);
                    self.spawn_proj(Proj {
                        alive: true,
                        kind: PROJ_ARROW,
                        x: tx,
                        y: ty,
                        tx: ex,
                        ty: ey,
                        target: target as i16,
                        dmg,
                        splash: 0,
                        speed: 360,
                    });
                    self.spawn_fx(Fx::muzzle(tx, ty));
                }
                T_CANNON => {
                    let dmg = tower_dmg(kind, level);
                    let splash = tower_splash(kind, level);
                    self.spawn_proj(Proj {
                        alive: true,
                        kind: PROJ_CANNON,
                        x: tx,
                        y: ty,
                        tx: ex,
                        ty: ey,
                        target: target as i16,
                        dmg,
                        splash,
                        speed: 190,
                    });
                    self.spawn_fx(Fx::muzzle(tx, ty));
                }
                T_FROST => {
                    let dmg = tower_dmg(kind, level);
                    let slow_pct = tower_slow(kind, level);
                    let mut mask = 0u64;
                    for ei in 0..MAX_ENEMIES {
                        let e = &self.enemies[ei];
                        if !e.alive {
                            continue;
                        }
                        let dx = e.x - tx;
                        let dy = e.y - ty;
                        if dx * dx + dy * dy <= range2 {
                            mask |= 1u64 << ei;
                        }
                    }
                    for ei in 0..MAX_ENEMIES {
                        if mask & (1u64 << ei) != 0 {
                            let e = &mut self.enemies[ei];
                            e.slow_t = SLOW_TICKS;
                            if slow_pct > e.slow_pct {
                                e.slow_pct = slow_pct;
                            }
                        }
                    }
                    for ei in 0..MAX_ENEMIES {
                        if mask & (1u64 << ei) != 0 {
                            self.hit_enemy(ei, dmg);
                        }
                    }
                    self.spawn_fx(Fx::frost(tx, ty, range));
                }
                T_TESLA => {
                    let dmg = tower_dmg(kind, level);
                    let jumps = tower_chain(kind, level) as usize;
                    let mut hit_mask = 0u64;
                    let mut cur = target;
                    let mut px = tx;
                    let mut py = ty;
                    for j in 0..jumps {
                        if hit_mask & (1u64 << cur) != 0 || !self.enemies[cur].alive {
                            break;
                        }
                        let hx = self.enemies[cur].x;
                        let hy = self.enemies[cur].y;
                        let seed = self.rng() as u16;
                        self.spawn_fx(Fx::arc(px, py, hx, hy, seed));
                        self.hit_enemy(cur, dmg);
                        hit_mask |= 1u64 << cur;
                        px = hx;
                        py = hy;
                        if j + 1 == jumps {
                            break;
                        }
                        // наступна ціль ланцюга — найближчий живий ворог у радіусі стрибка
                        let mut next: Option<usize> = None;
                        let mut best_d2 = CHAIN_RANGE * CHAIN_RANGE;
                        for ei in 0..MAX_ENEMIES {
                            if hit_mask & (1u64 << ei) != 0 {
                                continue;
                            }
                            let e = &self.enemies[ei];
                            if !e.alive {
                                continue;
                            }
                            let dx = e.x - hx;
                            let dy = e.y - hy;
                            let d2 = dx * dx + dy * dy;
                            if d2 <= best_d2 && d2 < CHAIN_RANGE * CHAIN_RANGE {
                                let better = match next {
                                    None => true,
                                    Some(n) => d2 < {
                                        let o = &self.enemies[n];
                                        let ox = o.x - hx;
                                        let oy = o.y - hy;
                                        ox * ox + oy * oy
                                    },
                                };
                                if better {
                                    best_d2 = d2;
                                    next = Some(ei);
                                }
                            }
                        }
                        match next {
                            Some(n) => cur = n,
                            None => break,
                        }
                    }
                }
                _ => {}
            }
        }

        // ── Снаряди
        for pi in 0..MAX_PROJS {
            if !self.projs[pi].alive {
                continue;
            }
            let kind = self.projs[pi].kind;
            let target = self.projs[pi].target;
            if target >= 0 && (target as usize) < MAX_ENEMIES {
                let ti = target as usize;
                if self.enemies[ti].alive {
                    self.projs[pi].tx = self.enemies[ti].x;
                    self.projs[pi].ty = self.enemies[ti].y;
                } else if kind == PROJ_ARROW {
                    self.projs[pi].alive = false;
                    continue;
                }
            }
            let dx = self.projs[pi].tx - self.projs[pi].x;
            let dy = self.projs[pi].ty - self.projs[pi].y;
            let speed = self.projs[pi].speed;
            let d2 = dx * dx + dy * dy;
            let reach = speed + 40;
            if d2 <= reach * reach {
                let px = self.projs[pi].tx;
                let py = self.projs[pi].ty;
                let kind = self.projs[pi].kind;
                let dmg = self.projs[pi].dmg;
                let splash = self.projs[pi].splash;
                let target = self.projs[pi].target;
                self.projs[pi].alive = false;
                if kind == PROJ_ARROW {
                    if target >= 0 {
                        self.hit_enemy(target as usize, dmg);
                    }
                    self.spawn_fx(Fx::spark(px, py));
                } else {
                    self.spawn_fx(Fx::boom(px, py, splash));
                    for ei in 0..MAX_ENEMIES {
                        if !self.enemies[ei].alive {
                            continue;
                        }
                        let ex = self.enemies[ei].x;
                        let ey = self.enemies[ei].y;
                        let ddx = ex - px;
                        let ddy = ey - py;
                        if ddx * ddx + ddy * ddy <= splash * splash {
                            self.hit_enemy(ei, dmg);
                        }
                    }
                }
            } else {
                let dist = isqrt(d2 as u64) as i32;
                if dist > 0 {
                    self.projs[pi].x += dx * speed / dist;
                    self.projs[pi].y += dy * speed / dist;
                }
            }
        }

        // ── Ефекти: час життя
        for f in self.fx.iter_mut() {
            if !f.alive {
                continue;
            }
            if f.ttl > 0 {
                f.ttl -= 1;
            }
            if f.ttl == 0 {
                f.alive = false;
            }
        }

        // ── Перемога
        if self.wave >= WAVES && self.spawn_left == 0 && self.alive_enemies() == 0 {
            self.over = OVER_WIN;
        }
    }

    // ── Автопілот (DEMO) ─────────────────────────────────────────────────────

    /// Рахує покриття шляху для клітинки (скільки семплів шляху в радіусі).
    fn tile_coverage(&self, col: i32, row: i32, range: i32) -> i32 {
        let tx = col * PM;
        let ty = row * PM;
        let range2 = range * range;
        let mut score = 0i32;
        let mut d = 0i32;
        while d < PATH_LEN {
            let (px, py) = pos_at_path(d);
            let dx = px - tx;
            let dy = py - ty;
            if dx * dx + dy * dy <= range2 {
                score += 1;
            }
            d += 500;
        }
        score
    }

    fn best_build_tile(&self, kind: u8) -> Option<(i32, i32)> {
        let range = tower_range(kind, 1) - 200;
        let mut best: Option<(i32, i32)> = None;
        let mut best_score = 2i32;
        for row in 0..GRID {
            for col in 0..GRID {
                if !self.is_buildable(col, row) {
                    continue;
                }
                let s = self.tile_coverage(col, row, range);
                if s > best_score {
                    best_score = s;
                    best = Some((col, row));
                }
            }
        }
        best
    }

    /// Один крок автопілота: будує/прокачує вежі й кличе хвилі раніше.
    pub fn ai_step(&mut self) {
        if self.over != OVER_NONE {
            return;
        }
        // 1) достроковий виклик наступної хвилі, коли на карті тихо
        let window = if self.wave == 0 {
            FIRST_PREP_TICKS
        } else {
            PREP_TICKS
        };
        let elapsed = window.saturating_sub(self.next_wave_t);
        if self.can_call_next()
            && elapsed >= 100
            && self.alive_enemies() == 0
            && self.towers_alive() >= 2
        {
            self.call_next_wave();
        }

        // 2) склад веж
        let mut counts = [0u16; TOWER_KINDS];
        for t in self.towers.iter() {
            if t.alive {
                counts[t.kind as usize] += 1;
            }
        }
        let w = self.wave.max(1);
        let targets = [
            4 + w / 2, // стрілецькі
            2 + w / 3, // гармати
            1 + w / 4, // крижані шпилі
            w / 4,     // тесли
        ];

        // 3) будівництво (пріоритет: стрільці → мороз → гармати → тесла)
        const ORDER: [u8; 4] = [T_ARROW, T_FROST, T_CANNON, T_TESLA];
        for &kind in ORDER.iter() {
            let target = targets[kind as usize];
            if counts[kind as usize] >= target {
                continue;
            }
            let cost = tower_build_cost(kind) as u32;
            if self.gold < cost {
                continue;
            }
            // ранні вежі: спершу 2 стрільці, решта — за планом
            if let Some((col, row)) = self.best_build_tile(kind) {
                if self.place_tower(col, row, kind) {
                    return;
                }
            }
        }

        // 4) прокачка, коли є запас золота
        if self.gold >= 120 || self.towers_alive() >= 8 {
            let mut best: Option<(usize, u16)> = None;
            for (i, t) in self.towers.iter().enumerate() {
                if !t.alive || t.level >= MAX_LEVEL {
                    continue;
                }
                let c = tower_upgrade_cost(t.kind, t.level);
                if c == 0 || self.gold < c as u32 {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((_, bc)) => c < bc,
                };
                if better {
                    best = Some((i, c));
                }
            }
            if let Some((i, _)) = best {
                self.upgrade_tower(i);
            }
        }
    }

    // ── Самотест на залізі ──────────────────────────────────────────────────

    /// Швидка перевірка інваріантів прошивки; повертає `(виконано, провалено)`.
    pub fn selftest() -> (u32, u32) {
        let mut run = 0u32;
        let mut failed = 0u32;
        macro_rules! check {
            ($cond:expr) => {{
                run += 1;
                if !$cond {
                    failed += 1;
                }
            }};
        }

        check!(PATH_LEN == PATH[PATH_N - 1].d);
        check!(PATH_LEN == 37_000);
        check!(GRID == 9 && CELLS == 81);
        check!(wave_count(1) == 6 && wave_count(WAVES) == 27);
        check!(wave_bosses(5) == 1 && wave_bosses(10) == 2 && wave_bosses(15) == 3);
        check!(wave_kind(1, 0, 6) != E_BOSS);
        check!(wave_kind(5, wave_count(5) - 1, wave_count(5)) == E_BOSS);
        check!(wave_hp_pct(1) == 100 && wave_hp_pct(WAVES) > 200);
        check!(tower_dmg(T_ARROW, 2) > tower_dmg(T_ARROW, 1));
        check!(tower_range(T_TESLA, 1) > tower_range(T_CANNON, 1));
        check!(tower_upgrade_cost(T_ARROW, MAX_LEVEL) == 0);

        // шлях проходить через очікувані клітинки
        check!(tile_on_path(0, 1) && tile_on_path(6, 1) && tile_on_path(6, 3));
        check!(tile_on_path(1, 3) && tile_on_path(7, 5) && tile_on_path(8, 8));
        check!(!tile_on_path(0, 0) && !tile_on_path(4, 4) && !tile_on_path(8, 0));
        let path_tiles = (0..GRID)
            .flat_map(|r| (0..GRID).map(move |c| (c, r)))
            .filter(|&(c, r)| tile_on_path(c, r))
            .count();
        check!(path_tiles == 36);

        let mut g = Game::new(1);
        check!(g.gold == START_GOLD && g.lives == START_LIVES);
        check!(!g.place_tower(0, 1, T_ARROW)); // шлях
        check!(!g.place_tower(-1, 0, T_ARROW)); // поза картою
        check!(g.place_tower(0, 0, T_ARROW));
        check!(g.gold == START_GOLD - tower_build_cost(T_ARROW) as u32);
        check!(!g.place_tower(0, 0, T_ARROW)); // зайнято
        let ti = g.tower_at_cell(0, 0).unwrap();
        g.gold = 500;
        check!(g.upgrade_tower(ti));
        check!(g.towers[ti].level == 2);
        let before = g.gold;
        check!(g.sell_tower(ti));
        check!(g.gold > before && g.tower_at_cell(0, 0).is_none());

        // бій: стрілецька вежа вбиває гобліна
        let mut g2 = Game::new(2);
        g2.gold = 1000;
        check!(g2.place_tower(0, 0, T_ARROW));
        check!(g2.spawn_enemy(E_GRUNT));
        let mut killed = false;
        for _ in 0..600 {
            g2.tick();
            if g2.kills > 0 {
                killed = true;
                break;
            }
        }
        check!(killed);

        // прорив знімає життя; при 0 — поразка
        let mut g3 = Game::new(3);
        g3.spawn_enemy(E_GRUNT);
        g3.enemies[0].dist = PATH_LEN - 20;
        for _ in 0..10 {
            g3.tick();
        }
        check!(g3.lives < START_LIVES);
        g3.lives = 1;
        if g3.enemies.iter().all(|e| !e.alive) {
            g3.spawn_enemy(E_GRUNT);
            let idx = g3.enemies.iter().position(|e| e.alive).unwrap();
            g3.enemies[idx].dist = PATH_LEN - 1;
            g3.tick();
        }
        check!(g3.over == OVER_LOSE);

        // перемога
        let mut g4 = Game::new(4);
        g4.wave = WAVES;
        g4.spawn_left = 0;
        g4.tick();
        check!(g4.over == OVER_WIN);

        (run, failed)
    }
}

// ── Хост-тести (`rustc --test games/bastion/src/game.rs`) ─────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Game {
        Game::new(12345)
    }

    #[test]
    fn path_geometry() {
        assert_eq!(PATH_LEN, 37_000);
        assert_eq!(PATH[PATH_N - 1].d, PATH_LEN);
        assert_eq!(pos_at_path(0), (-1000, 1000));
        assert_eq!(pos_at_path(7000), (6000, 1000));
        assert_eq!(pos_at_path(9000), (6000, 3000));
        assert_eq!(pos_at_path(PATH_LEN), (9000, 8000));
        // усі сегменти осьові
        for i in 0..PATH_N - 1 {
            let (x1, y1) = PATH_WP[i];
            let (x2, y2) = PATH_WP[i + 1];
            assert!(x1 == x2 || y1 == y2, "сегмент {i} не осьовий");
        }
        let mut n = 0;
        for r in 0..GRID {
            for c in 0..GRID {
                if tile_on_path(c, r) {
                    n += 1;
                }
            }
        }
        assert_eq!(n, 36);
        let g = fresh();
        assert_eq!(g.path_tile.iter().filter(|&&b| b).count(), 36);
    }

    #[test]
    fn start_state() {
        let g = fresh();
        assert_eq!(g.gold, START_GOLD);
        assert_eq!(g.lives, START_LIVES);
        assert_eq!(g.wave, 0);
        assert_eq!(g.over, OVER_NONE);
        assert_eq!(g.next_wave_t, FIRST_PREP_TICKS);
        assert_eq!(g.alive_enemies(), 0);
    }

    #[test]
    fn build_rules_and_cost() {
        let mut g = fresh();
        assert!(!g.place_tower(0, 1, T_ARROW)); // шлях
        assert!(!g.place_tower(9, 0, T_ARROW)); // поза картою
        assert!(!g.place_tower(0, 0, 99)); // немає такого виду
        assert!(g.place_tower(0, 0, T_ARROW));
        assert_eq!(g.gold, START_GOLD - 60);
        assert!(!g.is_buildable(0, 0));
        assert!(g.is_buildable(0, 2));
        assert_eq!(g.tower_at_cell(0, 0), Some(0));
        g.gold = 0;
        assert!(!g.place_tower(0, 2, T_CANNON));
    }

    #[test]
    fn upgrade_and_sell_economics() {
        let mut g = fresh();
        g.gold = 1000;
        assert!(g.place_tower(0, 0, T_ARROW));
        let ti = g.tower_at_cell(0, 0).unwrap();
        assert_eq!(g.upgrade_cost(ti), 50);
        assert!(g.upgrade_tower(ti));
        assert_eq!(g.towers[ti].level, 2);
        assert_eq!(g.upgrade_cost(ti), 90);
        assert!(g.upgrade_tower(ti));
        assert_eq!(g.towers[ti].level, 3);
        assert_eq!(g.upgrade_cost(ti), 0);
        assert!(!g.upgrade_tower(ti));
        let spent = g.towers[ti].spent;
        assert_eq!(spent, 60 + 50 + 90);
        let gold_before = g.gold;
        assert!(g.sell_tower(ti));
        assert_eq!(g.gold, gold_before + spent as u32 * 70 / 100);
        assert!(g.tower_at_cell(0, 0).is_none());
        assert!(!g.towers[ti].alive);
    }

    #[test]
    fn arrow_kills_grunt() {
        let mut g = fresh();
        g.gold = 1000;
        assert!(g.place_tower(0, 0, T_ARROW));
        let gold0 = g.gold;
        assert!(g.spawn_enemy(E_GRUNT));
        let mut ticks = 0;
        while g.kills == 0 && ticks < 1200 {
            g.tick();
            ticks += 1;
        }
        assert_eq!(g.kills, 1, "стрілець не вбив гобліна за 60 с");
        assert_eq!(g.gold, gold0 + enemy_stats(E_GRUNT).reward as u32);
        assert_eq!(g.score, enemy_stats(E_GRUNT).reward as u32 * 10);
        assert_eq!(g.alive_enemies(), 0);
    }

    #[test]
    fn frost_slows_enemy() {
        let mut g = fresh();
        g.gold = 1000;
        assert!(g.place_tower(0, 0, T_FROST));
        assert!(g.spawn_enemy(E_BRUTE));
        let mut slowed = false;
        for _ in 0..400 {
            g.tick();
            if g.enemies[0].alive && g.enemies[0].slow_t > 0 {
                slowed = true;
                break;
            }
        }
        assert!(slowed, "крижаний шпиль не сповільнив ворога");
        assert!(g.enemies[0].slow_pct >= 35);
    }

    #[test]
    fn cannon_splash_hits_group() {
        let mut g = fresh();
        g.gold = 1000;
        // гармата в (3,1)? (3,1) — шлях; беремо (3,0) поруч із шляхом ряд 1
        assert!(g.place_tower(3, 0, T_CANNON));
        for _ in 0..5 {
            assert!(g.spawn_enemy(E_GRUNT));
        }
        // ставимо всіх поруч на шляху
        for e in g.enemies.iter_mut().filter(|e| e.alive) {
            e.dist = 3000;
            let (x, y) = pos_at_path(e.dist);
            e.x = x;
            e.y = y;
        }
        for _ in 0..600 {
            g.tick();
            if g.kills > 0 {
                break;
            }
        }
        assert!(g.kills >= 2, "сплеш гармати зачепив лише {}", g.kills);
    }

    #[test]
    fn tesla_chains() {
        let mut g = fresh();
        g.gold = 1000;
        // тесла в (5,0): поруч шлях на (5,1)
        assert!(g.place_tower(5, 0, T_TESLA));
        for _ in 0..3 {
            assert!(g.spawn_enemy(E_GRUNT));
        }
        for (i, e) in g.enemies.iter_mut().filter(|e| e.alive).enumerate() {
            e.dist = 5000 + i as i32 * 100;
            let (x, y) = pos_at_path(e.dist);
            e.x = x;
            e.y = y;
            e.hp = 10; // щоб один заряд убив, але перевіримо кількість уражених
        }
        let mut saw_arc = false;
        for _ in 0..40 {
            g.tick();
            if g.fx.iter().any(|f| f.alive && f.kind == FX_ARC) {
                saw_arc = true;
            }
        }
        assert!(saw_arc, "тесла не дала дуги");
        assert!(g.kills >= 2, "ланцюг тесли вразив лише {}", g.kills);
    }

    #[test]
    fn leak_costs_lives_and_loses() {
        let mut g = fresh();
        assert!(g.spawn_enemy(E_BRUTE));
        g.enemies[0].dist = PATH_LEN - 10;
        for _ in 0..4 {
            g.tick();
        }
        assert_eq!(g.lives, START_LIVES - enemy_stats(E_BRUTE).leak);
        assert_eq!(g.over, OVER_NONE);

        g.lives = 1;
        assert!(g.spawn_enemy(E_GRUNT));
        let idx = g.enemies.iter().position(|e| e.alive).unwrap();
        g.enemies[idx].dist = PATH_LEN - 10;
        g.tick();
        assert_eq!(g.lives, 0);
        assert_eq!(g.over, OVER_LOSE);
        // після поразки симуляція стоїть
        let t = g.tick_n;
        g.tick();
        assert_eq!(g.tick_n, t);
    }

    #[test]
    fn waves_launch_and_spawn() {
        let mut g = fresh();
        for _ in 0..FIRST_PREP_TICKS {
            g.tick();
        }
        assert_eq!(g.wave, 1);
        assert!(g.spawn_left > 0 || g.alive_enemies() > 0);
        // довипускаємо хвилю (165 тіків) — раніше, ніж таймер наступної (300)
        for _ in 0..200 {
            g.tick();
        }
        assert_eq!(g.wave, 1);
        assert_eq!(g.spawn_left, 0);
        assert_eq!(g.alive_enemies() as u16, wave_count(1));
        // наступна хвиля стартує за таймером
        for _ in 0..PREP_TICKS + 2 {
            g.tick();
        }
        assert_eq!(g.wave, 2);
        assert_eq!(g.spawn_count, wave_count(2));
    }

    #[test]
    fn early_call_gives_bonus_and_launches() {
        let mut g = fresh();
        // не раніше, поки хвиля ще не довипустилась
        for _ in 0..FIRST_PREP_TICKS - 50 {
            g.tick();
        }
        assert_eq!(g.wave, 0);
        let gold0 = g.gold;
        assert!(g.can_call_next());
        assert!(g.call_next_wave());
        assert_eq!(g.wave, 1);
        assert!(g.gold > gold0);
        assert!(!g.can_call_next()); // хвиля 1 ще не довипустилась
        assert!(!g.call_next_wave());
    }

    #[test]
    fn win_after_all_waves() {
        let mut g = fresh();
        g.wave = WAVES;
        g.spawn_left = 0;
        g.tick();
        assert_eq!(g.over, OVER_WIN);
    }

    #[test]
    fn demo_ai_makes_progress() {
        let mut g = fresh();
        let mut max_wave = 0;
        let mut min_lives = g.lives;
        for _ in 0..(20 * 60 * 10) {
            g.tick();
            if g.tick_n % 4 == 0 {
                g.ai_step();
            }
            max_wave = max_wave.max(g.wave);
            min_lives = min_lives.min(g.lives);
            if g.over != OVER_NONE {
                break;
            }
        }
        println!(
            "DEMO: over={} t={}s wave={} kills={} score={} gold={} lives={} towers={}",
            g.over,
            g.tick_n / TICKS_PER_SEC,
            g.wave,
            g.kills,
            g.score,
            g.gold,
            g.lives,
            g.towers_alive()
        );
        assert!(max_wave >= 8, "автопілот дійшов лише до хвилі {max_wave}");
        assert!(g.kills >= 60, "автопілот убив лише {}", g.kills);
        assert!(g.over != OVER_LOSE || max_wave >= 10, "автопілот програв надто рано");
    }

    #[test]
    fn deterministic_for_same_seed() {
        let mut a = Game::new(777);
        let mut b = Game::new(777);
        for i in 0..800 {
            a.tick();
            b.tick();
            if i % 4 == 0 {
                a.ai_step();
                b.ai_step();
            }
        }
        assert_eq!(a.gold, b.gold);
        assert_eq!(a.kills, b.kills);
        assert_eq!(a.wave, b.wave);
        assert_eq!(a.alive_enemies(), b.alive_enemies());
        assert_eq!(a.towers_alive(), b.towers_alive());
        assert_eq!(a.score, b.score);
    }

    #[test]
    fn selftest_passes() {
        let (run, failed) = Game::selftest();
        assert!(run >= 25);
        assert_eq!(failed, 0);
    }
}
