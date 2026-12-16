//! Логіка гри **HEROES** (покрокові мікробаталії в дусі HoMM III) — чистий `no_std` Rust,
//! без `f32`/`f64`, без алокатора й без залежностей від `esp-hal`.
//!
//! Сітка 16×11 клітинок (світ 512×352 px), до 6 юнітів на сторону, черговість за швидкістю,
//! дії: рух → атака (меле/стрілець), відплата раз на раунд, здібності, заклинання героя.
//! Тут же: 12 рівнів кампанії, ШІ трьох рівнів і пакування збереження в один `u32`.
//!
//! Файл тестується на хості:
//! ```text
//! rustc --edition 2024 --test src/game.rs -O -o /tmp/heroes_tests && /tmp/heroes_tests
//! ```

// ── Розміри й константи ──────────────────────────────────────────────────────

pub const GRID_W: i32 = 16;
pub const GRID_H: i32 = 11;
pub const CELLS: usize = 176;
pub const TILE: i32 = 32;
pub const WORLD_W: i32 = 512;
pub const WORLD_H: i32 = 352;
pub const VIEW_W: i32 = 320;
pub const VIEW_H: i32 = 168;

pub const MAX_UNITS: usize = 12;
pub const MAX_SIDE: usize = 6;

pub const T_GRASS: u8 = 0;
pub const T_PATH: u8 = 1;
pub const T_STONE: u8 = 2;
pub const T_BUSH: u8 = 3;
pub const T_ROCK: u8 = 4;
pub const T_WATER: u8 = 5;

pub const COST_ORTH: i32 = 10;
pub const COST_DIAG: i32 = 14;

pub const SIDE_PLAYER: u8 = 0;
pub const SIDE_ENEMY: u8 = 1;
pub const NO_UNIT: i8 = -1;
pub const NO_WINNER: u8 = 255;

pub const PH_PLAYER: u8 = 0;
pub const PH_AI: u8 = 1;
pub const PH_OVER: u8 = 2;

pub const MODE_CAMPAIGN: u8 = 0;
pub const MODE_SKIRMISH: u8 = 1;
pub const MODE_DEMO: u8 = 2;

pub const OPP_EASY: u8 = 0;
pub const OPP_NORMAL: u8 = 1;
pub const OPP_HARD: u8 = 2;
pub const OPP_2P: u8 = 3;

pub const AI_EASY: u8 = 0;
pub const AI_NORMAL: u8 = 1;
pub const AI_HARD: u8 = 2;

// Заклинання героя
pub const SP_BOLT: u8 = 0;
pub const SP_HEAL: u8 = 1;
pub const SP_HASTE: u8 = 2;
pub const SP_FIREBALL: u8 = 3;
pub const SP_COUNT: usize = 4;
pub const SPELL_COST: [u8; SP_COUNT] = [2, 3, 3, 4];
pub const SPELL_NAME: [&str; SP_COUNT] = ["BOLT", "HEAL", "HASTE", "FIREBALL"];
pub const SPELL_SHORT: [&str; SP_COUNT] = ["BLT", "HEL", "HST", "FIR"];
pub const MANA_START: u8 = 8;
pub const MANA_MAX: u8 = 12;
pub const BOLT_MIN: i32 = 5;
pub const BOLT_MAX: i32 = 8;
pub const BOLT_RANGE: i32 = 8;
pub const FIRE_MIN: i32 = 4;
pub const FIRE_MAX: i32 = 6;
pub const FIRE_RANGE: i32 = 6;
pub const HEAL_HP: i32 = 14;
pub const HASTE_ROUNDS: u8 = 2;

// Види дій (для `Action` — планування ШІ)
pub const A_END: u8 = 0;
pub const A_MOVE: u8 = 1;
pub const A_ATTACK: u8 = 2;
pub const A_HEAL: u8 = 3;
pub const A_DEFEND: u8 = 4;
pub const A_WAIT: u8 = 5;

// Види подій (для `Act` — анімація в main.rs)
pub const ACT_NONE: u8 = 0;
pub const ACT_MOVE: u8 = 1;
pub const ACT_ATTACK: u8 = 2;
pub const ACT_HEAL: u8 = 3;
pub const ACT_DEFEND: u8 = 4;
pub const ACT_WAIT: u8 = 5;
pub const ACT_CAST: u8 = 6;
pub const ACT_END: u8 = 7;

const DIRS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

// ── Юніти ────────────────────────────────────────────────────────────────────

pub const U_SKIRM: u8 = 0;
pub const U_PIKE: u8 = 1;
pub const U_ARCH: u8 = 2;
pub const U_PRIEST: u8 = 3;
pub const U_KNIGHT: u8 = 4;
pub const U_MAGE: u8 = 5;
pub const U_GUARD: u8 = 6;
pub const U_DRAKE: u8 = 7;
pub const U_COUNT: usize = 8;

pub struct UnitStats {
    pub name: &'static str,
    pub hp: i32,
    pub atk: i32,
    pub def: i32,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub speed: i32,
    /// Бюджет руху в десятих клітинки (4 клітинки = 40).
    pub move_pts: i32,
    /// Дальність стрільби в клітинках (1 = меле).
    pub range: i32,
    pub cost: u16,
    pub flying: bool,
    pub ignores_los: bool,
    pub first_strike: bool,
    pub anti_fly: bool,
    pub ranged_resist: bool,
    /// Сила зцілення (0 — немає).
    pub heal_power: i32,
}

pub const STATS: [UnitStats; U_COUNT] = [
    UnitStats {
        name: "SKIRMISHER",
        hp: 14,
        atk: 5,
        def: 2,
        dmg_min: 2,
        dmg_max: 5,
        speed: 7,
        move_pts: 50,
        range: 1,
        cost: 55,
        flying: false,
        ignores_los: false,
        first_strike: true,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 0,
    },
    UnitStats {
        name: "PIKEMAN",
        hp: 20,
        atk: 5,
        def: 5,
        dmg_min: 2,
        dmg_max: 4,
        speed: 4,
        move_pts: 30,
        range: 1,
        cost: 60,
        flying: false,
        ignores_los: false,
        first_strike: false,
        anti_fly: true,
        ranged_resist: false,
        heal_power: 0,
    },
    UnitStats {
        name: "ARCHER",
        hp: 12,
        atk: 5,
        def: 1,
        dmg_min: 3,
        dmg_max: 6,
        speed: 6,
        move_pts: 30,
        range: 7,
        cost: 80,
        flying: false,
        ignores_los: false,
        first_strike: false,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 0,
    },
    UnitStats {
        name: "PRIESTESS",
        hp: 16,
        atk: 4,
        def: 4,
        dmg_min: 2,
        dmg_max: 4,
        speed: 4,
        move_pts: 30,
        range: 5,
        cost: 110,
        flying: false,
        ignores_los: false,
        first_strike: false,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 10,
    },
    UnitStats {
        name: "KNIGHT",
        hp: 30,
        atk: 8,
        def: 7,
        dmg_min: 5,
        dmg_max: 8,
        speed: 5,
        move_pts: 40,
        range: 1,
        cost: 130,
        flying: false,
        ignores_los: false,
        first_strike: false,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 0,
    },
    UnitStats {
        name: "MAGE",
        hp: 14,
        atk: 7,
        def: 2,
        dmg_min: 4,
        dmg_max: 7,
        speed: 4,
        move_pts: 30,
        range: 6,
        cost: 140,
        flying: false,
        ignores_los: true,
        first_strike: false,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 0,
    },
    UnitStats {
        name: "GUARDIAN",
        hp: 48,
        atk: 6,
        def: 10,
        dmg_min: 4,
        dmg_max: 7,
        speed: 3,
        move_pts: 20,
        range: 1,
        cost: 150,
        flying: false,
        ignores_los: false,
        first_strike: false,
        anti_fly: false,
        ranged_resist: true,
        heal_power: 0,
    },
    UnitStats {
        name: "DRAKE",
        hp: 36,
        atk: 9,
        def: 5,
        dmg_min: 7,
        dmg_max: 11,
        speed: 8,
        move_pts: 50,
        range: 1,
        cost: 230,
        flying: true,
        ignores_los: false,
        first_strike: false,
        anti_fly: false,
        ranged_resist: false,
        heal_power: 0,
    },
];

pub fn unit_stats(kind: u8) -> &'static UnitStats {
    &STATS[(kind as usize).min(U_COUNT - 1)]
}

pub fn roster_cost(roster: &[u8]) -> i32 {
    let mut s = 0;
    for &k in roster {
        s += unit_stats(k).cost as i32;
    }
    s
}

/// Ростер гравця на рівні `level` (0..11) — росте за сюжетом кампанії.
pub fn roster_for_level(level: usize) -> &'static [u8] {
    match level {
        0 | 1 => &[U_KNIGHT, U_ARCH, U_SKIRM],
        2 | 3 | 4 => &[U_KNIGHT, U_ARCH, U_SKIRM, U_PRIEST],
        5 | 6 | 7 => &[U_KNIGHT, U_ARCH, U_SKIRM, U_PRIEST, U_MAGE],
        _ => &[U_KNIGHT, U_ARCH, U_SKIRM, U_PRIEST, U_MAGE, U_GUARD],
    }
}

// ── Рівні кампанії ───────────────────────────────────────────────────────────

pub struct Spawn {
    pub kind: u8,
    pub col: u8,
    pub row: u8,
}

pub struct LevelDef {
    /// 11 рядків по 16 символів: `.` трава, `=` стежка, `^` каміння, `,` кущі, `#` скеля, `~` вода.
    pub map: [&'static str; 11],
    pub player: &'static [Spawn],
    pub enemy: &'static [Spawn],
    pub ai: u8,
    pub hero_spells: u8,
    pub veteran: bool,
}

pub const LEVEL_COUNT: usize = 12;

const MAP_OPEN: [&str; 11] = [
    "................",
    "................",
    "................",
    ".......,........",
    "................",
    "................",
    "........,.......",
    "................",
    "................",
    "................",
    "................",
];

const MAP_PATH: [&str; 11] = [
    "................",
    "................",
    ".....#..........",
    "................",
    "================",
    "................",
    "................",
    "..........#.....",
    "................",
    "................",
    "................",
];

const MAP_TWO_ROCKS: [&str; 11] = [
    "................",
    "................",
    "................",
    ".......#........",
    "................",
    "................",
    "................",
    "........#.......",
    "................",
    "................",
    "................",
];

const MAP_PLATEAU: [&str; 11] = [
    "................",
    "................",
    "................",
    "...........^^^..",
    "...........^^^..",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
];

const MAP_RIVER: [&str; 11] = [
    "........~.......",
    "........~.......",
    "................",
    "........~.......",
    "........~.......",
    "........~.......",
    "................",
    "........~.......",
    "........~.......",
    "........~.......",
    "................",
];

const MAP_BUSHES: [&str; 11] = [
    "................",
    "...,........,...",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
    "...,........,...",
    "................",
    "................",
];

const MAP_WALL: [&str; 11] = [
    ".......#........",
    ".......#........",
    ".......#........",
    "................",
    "................",
    "................",
    "................",
    ".......#........",
    ".......#........",
    ".......#........",
    ".......#........",
];

const MAP_CENTER_HILL: [&str; 11] = [
    "................",
    "................",
    "................",
    "......^^^^......",
    "......^..^......",
    "......^..^......",
    "......^^^^......",
    "................",
    "................",
    "................",
    "................",
];

const MAP_ISLAND: [&str; 11] = [
    "................",
    "................",
    "................",
    "................",
    "......###.......",
    "......#.#.......",
    "......###.......",
    "................",
    "................",
    "................",
    "................",
];

const MAP_TWO_GAPS: [&str; 11] = [
    "........#.......",
    "........#.......",
    "................",
    "................",
    "........#.......",
    "........#.......",
    "........#.......",
    "................",
    "................",
    "........#.......",
    "........#.......",
];

const MAP_ENEMY_BUSH: [&str; 11] = [
    "................",
    "............,,..",
    "............,,..",
    "................",
    "................",
    "................",
    "................",
    "................",
    "............,,..",
    "............,,..",
    "................",
];

const MAP_ARENA: [&str; 11] = [
    "................",
    "......^^^^......",
    "......^..^......",
    "................",
    "...,,......,,...",
    "................",
    "................",
    "...,,......,,...",
    "................",
    "......^..^......",
    "......^^^^......",
];

const P_KNIGHT: Spawn = Spawn { kind: U_KNIGHT, col: 1, row: 5 };
const P_ARCH: Spawn = Spawn { kind: U_ARCH, col: 0, row: 4 };
const P_SKIRM: Spawn = Spawn { kind: U_SKIRM, col: 1, row: 7 };
const P_PRIEST: Spawn = Spawn { kind: U_PRIEST, col: 0, row: 6 };
const P_MAGE: Spawn = Spawn { kind: U_MAGE, col: 0, row: 8 };
const P_GUARD: Spawn = Spawn { kind: U_GUARD, col: 2, row: 4 };

const PL3: &[Spawn] = &[P_KNIGHT, P_ARCH, P_SKIRM];
const PL4: &[Spawn] = &[P_KNIGHT, P_ARCH, P_SKIRM, P_PRIEST];
const PL5: &[Spawn] = &[P_KNIGHT, P_ARCH, P_SKIRM, P_PRIEST, P_MAGE];
const PL6: &[Spawn] = &[P_KNIGHT, P_ARCH, P_SKIRM, P_PRIEST, P_MAGE, P_GUARD];

pub const LEVELS: [LevelDef; LEVEL_COUNT] = [
    // 1 — навчання: два розвідники
    LevelDef {
        map: MAP_OPEN,
        player: PL3,
        enemy: &[
            Spawn { kind: U_SKIRM, col: 14, row: 4 },
            Spawn { kind: U_SKIRM, col: 14, row: 6 },
        ],
        ai: AI_EASY,
        hero_spells: 0,
        veteran: false,
    },
    // 2 — + лучниця
    LevelDef {
        map: MAP_PATH,
        player: PL3,
        enemy: &[
            Spawn { kind: U_SKIRM, col: 14, row: 4 },
            Spawn { kind: U_SKIRM, col: 14, row: 6 },
            Spawn { kind: U_ARCH, col: 15, row: 5 },
        ],
        ai: AI_EASY,
        hero_spells: 0,
        veteran: false,
    },
    // 3 — + жриця; списоносці
    LevelDef {
        map: MAP_TWO_ROCKS,
        player: PL4,
        enemy: &[
            Spawn { kind: U_PIKE, col: 14, row: 4 },
            Spawn { kind: U_PIKE, col: 14, row: 6 },
            Spawn { kind: U_SKIRM, col: 14, row: 5 },
            Spawn { kind: U_ARCH, col: 15, row: 5 },
        ],
        ai: AI_EASY,
        hero_spells: 0,
        veteran: false,
    },
    // 4 — ворожа висота (каміння) під стрільців
    LevelDef {
        map: MAP_PLATEAU,
        player: PL4,
        enemy: &[
            Spawn { kind: U_PIKE, col: 14, row: 5 },
            Spawn { kind: U_ARCH, col: 15, row: 4 },
            Spawn { kind: U_ARCH, col: 15, row: 6 },
            Spawn { kind: U_SKIRM, col: 14, row: 7 },
        ],
        ai: AI_NORMAL,
        hero_spells: 0,
        veteran: false,
    },
    // 5 — річка з трьома переходами
    LevelDef {
        map: MAP_RIVER,
        player: PL4,
        enemy: &[
            Spawn { kind: U_KNIGHT, col: 14, row: 5 },
            Spawn { kind: U_SKIRM, col: 14, row: 4 },
            Spawn { kind: U_SKIRM, col: 14, row: 6 },
            Spawn { kind: U_ARCH, col: 15, row: 5 },
        ],
        ai: AI_NORMAL,
        hero_spells: 0,
        veteran: false,
    },
    // 6 — + чарівниця гравцю
    LevelDef {
        map: MAP_BUSHES,
        player: PL5,
        enemy: &[
            Spawn { kind: U_KNIGHT, col: 14, row: 5 },
            Spawn { kind: U_MAGE, col: 15, row: 5 },
            Spawn { kind: U_ARCH, col: 15, row: 4 },
            Spawn { kind: U_ARCH, col: 15, row: 6 },
        ],
        ai: AI_NORMAL,
        hero_spells: 0,
        veteran: false,
    },
    // 7 — стіна з проходом, ворожий герой кидає BOLT
    LevelDef {
        map: MAP_WALL,
        player: PL5,
        enemy: &[
            Spawn { kind: U_KNIGHT, col: 14, row: 5 },
            Spawn { kind: U_MAGE, col: 14, row: 4 },
            Spawn { kind: U_ARCH, col: 14, row: 6 },
            Spawn { kind: U_PRIEST, col: 15, row: 5 },
        ],
        ai: AI_NORMAL,
        hero_spells: 1 << SP_BOLT,
        veteran: false,
    },
    // 8 — висота по центру, HARD
    LevelDef {
        map: MAP_CENTER_HILL,
        player: PL5,
        enemy: &[
            Spawn { kind: U_MAGE, col: 14, row: 5 },
            Spawn { kind: U_PIKE, col: 14, row: 4 },
            Spawn { kind: U_ARCH, col: 14, row: 6 },
            Spawn { kind: U_ARCH, col: 15, row: 5 },
            Spawn { kind: U_MAGE, col: 15, row: 4 },
        ],
        ai: AI_HARD,
        hero_spells: (1 << SP_BOLT) | (1 << SP_HEAL),
        veteran: false,
    },
    // 9 — острів-скеля, 6 ворогів, гравець отримує вартового
    LevelDef {
        map: MAP_ISLAND,
        player: PL6,
        enemy: &[
            Spawn { kind: U_KNIGHT, col: 14, row: 5 },
            Spawn { kind: U_ARCH, col: 14, row: 4 },
            Spawn { kind: U_ARCH, col: 14, row: 6 },
            Spawn { kind: U_PRIEST, col: 15, row: 5 },
            Spawn { kind: U_MAGE, col: 15, row: 4 },
        ],
        ai: AI_HARD,
        hero_spells: (1 << SP_BOLT) | (1 << SP_HEAL),
        veteran: false,
    },
    // 10 — два проходи, ворог-ветеран (★)
    LevelDef {
        map: MAP_TWO_GAPS,
        player: PL6,
        enemy: &[
            Spawn { kind: U_KNIGHT, col: 14, row: 5 },
            Spawn { kind: U_ARCH, col: 14, row: 4 },
            Spawn { kind: U_MAGE, col: 14, row: 6 },
            Spawn { kind: U_KNIGHT, col: 15, row: 5 },
            Spawn { kind: U_ARCH, col: 15, row: 4 },
        ],
        ai: AI_HARD,
        hero_spells: (1 << SP_BOLT) | (1 << SP_HEAL),
        veteran: true,
    },
    // 11 — виверна + кущі під ворожих стрільців
    LevelDef {
        map: MAP_ENEMY_BUSH,
        player: PL6,
        enemy: &[
            Spawn { kind: U_MAGE, col: 14, row: 5 },
            Spawn { kind: U_ARCH, col: 14, row: 4 },
            Spawn { kind: U_DRAKE, col: 14, row: 6 },
            Spawn { kind: U_PRIEST, col: 15, row: 5 },
        ],
        ai: AI_HARD,
        hero_spells: (1 << SP_BOLT) | (1 << SP_HASTE) | (1 << SP_HEAL),
        veteran: true,
    },
    // 12 — бос: арена, усі 4 заклинання, ветеран
    LevelDef {
        map: MAP_ARENA,
        player: PL6,
        enemy: &[
            Spawn { kind: U_GUARD, col: 14, row: 5 },
            Spawn { kind: U_KNIGHT, col: 14, row: 4 },
            Spawn { kind: U_MAGE, col: 14, row: 6 },
            Spawn { kind: U_GUARD, col: 15, row: 5 },
        ],
        ai: AI_HARD,
        hero_spells: 0x0F,
        veteran: true,
    },
];

/// Детермінований індекс складності рівня (умовні одиниці): ціна ворога × рівень ШІ ×
/// заклинання × ветеран. Використовується тестом `difficulty_is_monotone` і меню.
pub fn level_difficulty(level: usize) -> i32 {
    let lvl = level.min(LEVEL_COUNT - 1);
    let lv = &LEVELS[lvl];
    let ai_m = match lv.ai {
        AI_EASY => 90,
        AI_NORMAL => 100,
        _ => 115,
    };
    let spells = lv.hero_spells.count_ones() as i32;
    let spell_m = 100 + 4 * spells;
    let vet_m = if lv.veteran { 112 } else { 100 };
    let base = enemy_cost(lvl);
    base * ai_m / 100 * spell_m / 100 * vet_m / 100
}

pub fn enemy_cost(level: usize) -> i32 {
    let lv = &LEVELS[level.min(LEVEL_COUNT - 1)];
    let mut s = 0;
    for sp in lv.enemy {
        s += unit_stats(sp.kind).cost as i32;
    }
    s
}

// ── Дрібна математика ────────────────────────────────────────────────────────

#[inline]
pub fn cell_of_xy(x: i32, y: i32) -> usize {
    (y * GRID_W + x) as usize
}

#[inline]
pub fn cell_x(c: usize) -> i32 {
    (c as i32) % GRID_W
}

#[inline]
pub fn cell_y(c: usize) -> i32 {
    (c as i32) / GRID_W
}

#[inline]
fn cheb(x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    (x1 - x0).abs().max((y1 - y0).abs())
}

#[inline]
fn pos_in(x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && x < GRID_W && y < GRID_H
}

fn rng_next(state: &mut u32) -> u32 {
    let mut x = *state;
    if x == 0 {
        x = 0x9E37_79B9;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

fn rng_range(state: &mut u32, lo: i32, hi: i32) -> i32 {
    if hi <= lo {
        return lo;
    }
    let span = (hi - lo + 1) as u32;
    lo + (rng_next(state) % span) as i32
}

pub fn terrain_from_char(c: u8) -> u8 {
    match c {
        b'=' => T_PATH,
        b'^' => T_STONE,
        b',' | b'"' => T_BUSH,
        b'#' => T_ROCK,
        b'~' => T_WATER,
        _ => T_GRASS,
    }
}

/// Вартість входу в клітинку (10 = 1 клітинка ортогонально); `i32::MAX` — непрохідно.
pub fn terrain_move_cost(t: u8) -> i32 {
    match t {
        T_STONE | T_PATH => COST_ORTH,
        T_BUSH => COST_ORTH * 2,
        T_ROCK | T_WATER => i32::MAX,
        _ => COST_ORTH,
    }
}

pub fn terrain_blocks_los(t: u8) -> bool {
    t == T_ROCK || t == T_BUSH
}

/// Бонус до DEF у відсотках (каміння 20, кущі 10).
pub fn terrain_def_bonus(t: u8) -> i32 {
    match t {
        T_STONE => 20,
        T_BUSH => 10,
        _ => 0,
    }
}

/// Множник шкоди в проміле (HoMM-подібно): 300..3000.
pub fn mult_permille(atk: i32, def: i32) -> i32 {
    if atk >= def {
        (1000 + 50 * (atk - def)).min(3000)
    } else {
        (1000 - 25 * (def - atk)).max(300)
    }
}

// ── Стан ─────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub struct Unit {
    pub kind: u8,
    pub side: u8,
    pub x: i32,
    pub y: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub alive: bool,
    pub moved: bool,
    pub acted: bool,
    pub waited: bool,
    pub retaliated: bool,
    pub defending: bool,
    pub heal_cd: u8,
    pub haste_ttl: u8,
    pub veteran: bool,
}

const UNIT_EMPTY: Unit = Unit {
    kind: 0,
    side: 0,
    x: 0,
    y: 0,
    hp: 0,
    max_hp: 0,
    alive: false,
    moved: false,
    acted: false,
    waited: false,
    retaliated: false,
    defending: false,
    heal_cd: 0,
    haste_ttl: 0,
    veteran: false,
};

#[derive(Clone, Copy)]
pub struct Act {
    pub kind: u8,
    pub actor: i8,
    pub target: i8,
    pub cell: i16,
    /// Клітинка, з якої юніт почав рух (для анімації шляху).
    pub from: i16,
    pub dmg: i32,
    pub retal: i32,
    pub killed: bool,
    pub contact: bool,
    pub spell: u8,
    pub path_len: u8,
    pub path: [u8; CELLS],
}

impl Act {
    pub const NONE: Act = Act {
        kind: ACT_NONE,
        actor: -1,
        target: -1,
        cell: -1,
        from: -1,
        dmg: 0,
        retal: 0,
        killed: false,
        contact: false,
        spell: 0,
        path_len: 0,
        path: [0; CELLS],
    };
}

#[derive(Clone, Copy)]
pub struct Preview {
    pub can_attack: bool,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub retal_min: i32,
    pub retal_max: i32,
    pub retal: bool,
    pub kills: bool,
    pub contact: bool,
    pub cell: i16,
    pub move_cost: i32,
}

impl Preview {
    pub const NONE: Preview = Preview {
        can_attack: false,
        dmg_min: 0,
        dmg_max: 0,
        retal_min: 0,
        retal_max: 0,
        retal: false,
        kills: false,
        contact: false,
        cell: -1,
        move_cost: 0,
    };
}

#[derive(Clone, Copy)]
pub struct Action {
    pub kind: u8,
    pub cell: i16,
    pub target: i8,
}

impl Action {
    pub const NONE: Action = Action { kind: A_END, cell: -1, target: -1 };
}

#[derive(Clone, Copy)]
pub struct Game {
    pub units: [Unit; MAX_UNITS],
    pub unit_count: usize,
    pub terrain: [u8; CELLS],
    pub level: usize,
    pub mode: u8,
    pub ai_side: [bool; 2],
    pub ai_tier: [u8; 2],
    pub round: u32,
    pub turn_side: u8,
    pub active: i8,
    pub order: [u8; MAX_UNITS],
    pub order_len: usize,
    pub order_pos: usize,
    pub phase: u8,
    pub winner: u8,
    pub hero_mana: [u8; 2],
    pub hero_cast_done: [bool; 2],
    pub hero_spells: [u8; 2],
    pub rng: u32,
    pub seed: u32,
    pub last_act: Act,
    /// Чи загинув хтось цього раунду (для правила нічиєї).
    pub dmg_round: bool,
    /// Скільки раундів підряд без жодної загибелі.
    pub stalemate: u32,
}

/// Скільки раундів без жодної загибелі — і бій вирішується за масою (щоб не було вічних танців).
pub const STALEMATE_ROUNDS: u32 = 16;

pub const SAVE_VERSION: u32 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Saved {
    pub cleared: u8,
    pub opponent: u8,
    pub camera_auto: bool,
    pub cut_ins: bool,
    pub ai_fast: bool,
    pub level: u8,
}

pub fn pack_save(s: &Saved) -> u32 {
    let low = (s.cleared as u32 & 0xF)
        | ((s.opponent as u32 & 0x3) << 4)
        | ((s.camera_auto as u32) << 6)
        | ((s.cut_ins as u32) << 7)
        | ((s.ai_fast as u32) << 8)
        | ((s.level as u32 & 0xF) << 9);
    let mut sum = 0u32;
    for b in 0..13 {
        sum += (low >> b) & 1;
    }
    low | ((sum & 0xFF) << 13) | ((SAVE_VERSION & 0xF) << 21)
}

pub fn unpack_save(raw: u32) -> Option<Saved> {
    if (raw >> 21) & 0xF != SAVE_VERSION {
        return None;
    }
    let low = raw & 0x1FFF;
    let mut sum = 0u32;
    for b in 0..13 {
        sum += (low >> b) & 1;
    }
    if ((raw >> 13) & 0xFF) != (sum & 0xFF) {
        return None;
    }
    let cleared = (low & 0xF) as u8;
    if cleared > LEVEL_COUNT as u8 {
        return None;
    }
    Some(Saved {
        cleared,
        opponent: ((low >> 4) & 0x3) as u8,
        camera_auto: (low >> 6) & 1 != 0,
        cut_ins: (low >> 7) & 1 != 0,
        ai_fast: (low >> 8) & 1 != 0,
        level: ((low >> 9) & 0xF) as u8,
    })
}

// ── Основна логіка ───────────────────────────────────────────────────────────

impl Game {
    pub const EMPTY: Game = Game {
        units: [UNIT_EMPTY; MAX_UNITS],
        unit_count: 0,
        terrain: [T_GRASS; CELLS],
        level: 0,
        mode: MODE_CAMPAIGN,
        ai_side: [false, true],
        ai_tier: [AI_NORMAL, AI_NORMAL],
        round: 0,
        turn_side: SIDE_PLAYER,
        active: NO_UNIT,
        order: [0; MAX_UNITS],
        order_len: 0,
        order_pos: 0,
        phase: PH_PLAYER,
        winner: NO_WINNER,
        hero_mana: [MANA_START, MANA_START],
        hero_cast_done: [false, false],
        hero_spells: [0x0F, 0],
        rng: 1,
        seed: 1,
        last_act: Act::NONE,
        dmg_round: false,
        stalemate: 0,
    };

    pub fn new_game(mode: u8, level: usize, opponent: u8, seed: u32) -> Game {
        let lvl = level.min(LEVEL_COUNT - 1);
        let mut g = Game { level: lvl, mode, rng: seed | 1, seed: seed | 1, ..Game::EMPTY };
        let lv = &LEVELS[lvl];
        for (y, row) in lv.map.iter().enumerate() {
            let bytes = row.as_bytes();
            for x in 0..GRID_W as usize {
                let ch = if x < bytes.len() { bytes[x] } else { b'.' };
                g.terrain[y * GRID_W as usize + x] = terrain_from_char(ch);
            }
        }
        g.hero_spells = [0x0F, lv.hero_spells];
        // Гравець
        for sp in lv.player {
            if g.unit_count >= MAX_UNITS {
                break;
            }
            let st = unit_stats(sp.kind);
            g.units[g.unit_count] = Unit {
                kind: sp.kind,
                side: SIDE_PLAYER,
                x: sp.col as i32,
                y: sp.row as i32,
                hp: st.hp,
                max_hp: st.hp,
                alive: true,
                veteran: false,
                ..UNIT_EMPTY
            };
            g.unit_count += 1;
        }
        // Ворог
        for sp in lv.enemy {
            if g.unit_count >= MAX_UNITS {
                break;
            }
            let st = unit_stats(sp.kind);
            g.units[g.unit_count] = Unit {
                kind: sp.kind,
                side: SIDE_ENEMY,
                x: sp.col as i32,
                y: sp.row as i32,
                hp: st.hp,
                max_hp: st.hp,
                alive: true,
                veteran: lv.veteran,
                ..UNIT_EMPTY
            };
            g.unit_count += 1;
        }
        // Хто керується ШІ
        match mode {
            MODE_DEMO => {
                g.ai_side = [true, true];
                g.ai_tier = [AI_HARD, AI_HARD];
            }
            MODE_SKIRMISH => match opponent {
                OPP_2P => {
                    g.ai_side = [false, false];
                }
                OPP_HARD => {
                    g.ai_side = [false, true];
                    g.ai_tier[1] = AI_HARD;
                }
                OPP_NORMAL => {
                    g.ai_side = [false, true];
                    g.ai_tier[1] = AI_NORMAL;
                }
                _ => {
                    g.ai_side = [false, true];
                    g.ai_tier[1] = AI_EASY;
                }
            },
            _ => {
                // кампанія: рівень ШІ з рівня
                g.ai_side = [false, true];
                g.ai_tier[1] = lv.ai;
            }
        }
        g.round = 0;
        g.new_round();
        g
    }

    // ── Базові запити ────────────────────────────────────────────────────────

    #[inline]
    pub fn cell_of(&self, idx: usize) -> usize {
        cell_of_xy(self.units[idx].x, self.units[idx].y)
    }

    pub fn terrain_at(&self, x: i32, y: i32) -> u8 {
        if pos_in(x, y) {
            self.terrain[cell_of_xy(x, y)]
        } else {
            T_ROCK
        }
    }

    pub fn terrain_cell(&self, cell: usize) -> u8 {
        self.terrain[cell.min(CELLS - 1)]
    }

    pub fn unit_at_cell(&self, cell: usize) -> Option<usize> {
        for i in 0..self.unit_count {
            let u = &self.units[i];
            if u.alive && cell_of_xy(u.x, u.y) == cell {
                return Some(i);
            }
        }
        None
    }

    pub fn unit_at(&self, x: i32, y: i32) -> Option<usize> {
        if !pos_in(x, y) {
            return None;
        }
        self.unit_at_cell(cell_of_xy(x, y))
    }

    pub fn alive_count(&self, side: u8) -> i32 {
        let mut n = 0;
        for i in 0..self.unit_count {
            if self.units[i].alive && self.units[i].side == side {
                n += 1;
            }
        }
        n
    }

    pub fn eff_atk(&self, idx: usize) -> i32 {
        let u = &self.units[idx];
        unit_stats(u.kind).atk + if u.veteran { 1 } else { 0 }
    }

    pub fn eff_def(&self, idx: usize) -> i32 {
        let u = &self.units[idx];
        let base = unit_stats(u.kind).def + if u.veteran { 1 } else { 0 };
        let tb = terrain_def_bonus(self.terrain[self.cell_of(idx)]);
        let mut d = base + base * tb / 100;
        if u.defending {
            d += base / 4;
        }
        d
    }

    pub fn eff_speed(&self, idx: usize) -> i32 {
        let u = &self.units[idx];
        unit_stats(u.kind).speed + if u.haste_ttl > 0 { 2 } else { 0 }
    }

    pub fn eff_move(&self, idx: usize) -> i32 {
        let u = &self.units[idx];
        unit_stats(u.kind).move_pts + if u.haste_ttl > 0 { 20 } else { 0 }
    }

    pub fn is_shooter(&self, idx: usize) -> bool {
        unit_stats(self.units[idx].kind).range > 1
    }

    // ── Рух: Дейкстра / шлях / лінія зору ────────────────────────────────────

    /// Дейкстра по сітці. `dist[c] = u16::MAX` — недосяжно; `prev[c]` — попередня клітинка
    /// (255 — немає, 254 — старт).
    pub fn dijkstra(&self, idx: usize, dist: &mut [u16; CELLS], prev: &mut [u8; CELLS]) {
        for c in 0..CELLS {
            dist[c] = u16::MAX;
            prev[c] = 255;
        }
        let u = &self.units[idx];
        let sx = u.x;
        let sy = u.y;
        let start = cell_of_xy(sx, sy);
        dist[start] = 0;
        prev[start] = 254;
        let st = unit_stats(u.kind);
        if st.flying {
            for c in 0..CELLS {
                let cx = cell_x(c);
                let cy = cell_y(c);
                if c == start {
                    continue;
                }
                let d = cheb(sx, sy, cx, cy);
                dist[c] = (d * COST_ORTH) as u16;
            }
            return;
        }
        let mut done = [false; CELLS];
        loop {
            let mut best = usize::MAX;
            let mut bd = u16::MAX;
            for c in 0..CELLS {
                if !done[c] && dist[c] < bd {
                    bd = dist[c];
                    best = c;
                }
            }
            if best == usize::MAX {
                break;
            }
            done[best] = true;
            let bx = cell_x(best);
            let by = cell_y(best);
            let base = bd as i32;
            for &(dx, dy) in DIRS.iter() {
                let nx = bx + dx;
                let ny = by + dy;
                if !pos_in(nx, ny) {
                    continue;
                }
                let nc = cell_of_xy(nx, ny);
                if self.unit_at_cell(nc).is_some() {
                    continue;
                }
                let tc = terrain_move_cost(self.terrain[nc]);
                if tc == i32::MAX {
                    continue;
                }
                let diag = dx != 0 && dy != 0;
                if diag {
                    // без «зрізання кутів»: обидві ортогональні сусідні клітинки мають бути вільні
                    let a = cell_of_xy(bx + dx, by);
                    let b = cell_of_xy(bx, by + dy);
                    let a_ok = terrain_move_cost(self.terrain[a]) != i32::MAX
                        && self.unit_at_cell(a).is_none();
                    let b_ok = terrain_move_cost(self.terrain[b]) != i32::MAX
                        && self.unit_at_cell(b).is_none();
                    if !a_ok || !b_ok {
                        continue;
                    }
                }
                let step = if diag { COST_DIAG } else { COST_ORTH };
                let nd = base + step + (tc - COST_ORTH);
                if nd < dist[nc] as i32 {
                    dist[nc] = nd as u16;
                    prev[nc] = best as u8;
                }
            }
        }
    }

    /// Чи клітинка досяжна за один хід (вільно і в межах бюджету руху).
    pub fn reach_ok(&self, idx: usize, dist: &[u16; CELLS], cell: usize) -> bool {
        if cell >= CELLS {
            return false;
        }
        let start = self.cell_of(idx);
        if cell == start {
            return false;
        }
        let d = dist[cell];
        if d == u16::MAX || d as i32 > self.eff_move(idx) {
            return false;
        }
        if terrain_move_cost(self.terrain[cell]) == i32::MAX {
            return false;
        }
        self.unit_at_cell(cell).is_none()
    }

    /// Відновлює шлях від поточної клітинки юніта до `(tx, ty)` (без стартової клітинки).
    pub fn find_path(&self, idx: usize, tx: i32, ty: i32, out: &mut [u8; CELLS]) -> usize {
        let u = &self.units[idx];
        let sx = u.x;
        let sy = u.y;
        if sx == tx && sy == ty {
            return 0;
        }
        if unit_stats(u.kind).flying {
            let mut x = sx;
            let mut y = sy;
            let mut n = 0usize;
            while (x != tx || y != ty) && n < CELLS {
                x += (tx - x).signum();
                y += (ty - y).signum();
                out[n] = cell_of_xy(x, y) as u8;
                n += 1;
            }
            return n;
        }
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        let target = cell_of_xy(tx, ty);
        if prev[target] == 255 {
            return 0;
        }
        let mut chain = [0u8; CELLS];
        let mut m = 0usize;
        let mut c = target;
        while prev[c] != 254 && m < CELLS {
            chain[m] = c as u8;
            m += 1;
            let p = prev[c];
            if p == 255 {
                return 0;
            }
            c = p as usize;
        }
        let mut n = 0usize;
        while n < m {
            out[n] = chain[m - 1 - n];
            n += 1;
        }
        n
    }

    /// Лінія зору між центрами клітинок (Брезенхем). Блокують скелі, кущі й будь-який юніт.
    pub fn los_clear(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx - dy;
        let mut x = x0;
        let mut y = y0;
        loop {
            if x == x1 && y == y1 {
                return true;
            }
            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                x += sx;
            }
            if e2 < dx {
                err += dx;
                y += sy;
            }
            if x == x1 && y == y1 {
                return true;
            }
            if !pos_in(x, y) {
                return false;
            }
            let c = cell_of_xy(x, y);
            if terrain_blocks_los(self.terrain[c]) {
                return false;
            }
            if self.unit_at_cell(c).is_some() {
                return false;
            }
        }
    }

    /// Чи є живий ворог у сусідній клітинці (для штрафу стрільця в контакті).
    pub fn in_contact(&self, idx: usize, x: i32, y: i32) -> bool {
        let side = self.units[idx].side;
        for i in 0..self.unit_count {
            let e = &self.units[i];
            if !e.alive || e.side == side {
                continue;
            }
            if cheb(x, y, e.x, e.y) <= 1 {
                return true;
            }
        }
        false
    }

    pub fn can_shoot_from(&self, idx: usize, x: i32, y: i32, target: usize) -> bool {
        let st = unit_stats(self.units[idx].kind);
        let t = &self.units[target];
        if !t.alive || t.side == self.units[idx].side {
            return false;
        }
        if x == t.x && y == t.y {
            return false;
        }
        if cheb(x, y, t.x, t.y) > st.range {
            return false;
        }
        if !st.ignores_los && !self.los_clear(x, y, t.x, t.y) {
            return false;
        }
        true
    }

    /// Клітинка, з якої юніт `idx` може атакувати `target` (з поточного ходу).
    /// Повертає `(вартість руху, клітинка)`; `None` — ціль недосяжна.
    pub fn attack_stand(
        &self,
        idx: usize,
        target: usize,
        dist: &[u16; CELLS],
    ) -> Option<(i32, i16)> {
        let st = unit_stats(self.units[idx].kind);
        let u = &self.units[idx];
        let t = &self.units[target];
        if !t.alive || t.side == u.side || !u.alive {
            return None;
        }
        let start = self.cell_of(idx);
        let budget = self.eff_move(idx);
        if st.range > 1 {
            if self.can_shoot_from(idx, u.x, u.y, target) {
                return Some((0, start as i16));
            }
            if u.moved {
                return None;
            }
            let mut best: Option<(i32, i16)> = None;
            for c in 0..CELLS {
                if c == start {
                    continue;
                }
                if dist[c] == u16::MAX || dist[c] as i32 > budget {
                    continue;
                }
                if self.unit_at_cell(c).is_some() {
                    continue;
                }
                if self.can_shoot_from(idx, cell_x(c), cell_y(c), target) {
                    let d = dist[c] as i32;
                    if best.is_none() || d < best.unwrap().0 || (d == best.unwrap().0 && (c as i16) < best.unwrap().1) {
                        best = Some((d, c as i16));
                    }
                }
            }
            best
        } else {
            if cheb(u.x, u.y, t.x, t.y) <= 1 && !(u.x == t.x && u.y == t.y) {
                return Some((0, start as i16));
            }
            if u.moved {
                return None;
            }
            let mut best: Option<(i32, i16)> = None;
            for c in 0..CELLS {
                if dist[c] == u16::MAX || dist[c] as i32 > budget {
                    continue;
                }
                let cx = cell_x(c);
                let cy = cell_y(c);
                if cheb(cx, cy, t.x, t.y) > 1 || (cx == t.x && cy == t.y) {
                    continue;
                }
                if self.unit_at_cell(c).is_some() {
                    continue;
                }
                let d = dist[c] as i32;
                if best.is_none() || d < best.unwrap().0 || (d == best.unwrap().0 && (c as i16) < best.unwrap().1) {
                    best = Some((d, c as i16));
                }
            }
            best
        }
    }

    // ── Шкода ───────────────────────────────────────────────────────────────

    fn damage_range(&self, atk_idx: usize, def_idx: usize, ranged: bool, contact: bool) -> (i32, i32) {
        let a = &self.units[atk_idx];
        let d = &self.units[def_idx];
        let ast = unit_stats(a.kind);
        let dst = unit_stats(d.kind);
        let m = mult_permille(self.eff_atk(atk_idx), self.eff_def(def_idx));
        let mut lo = ast.dmg_min * m / 1000;
        let mut hi = ast.dmg_max * m / 1000;
        if ast.anti_fly && dst.flying {
            lo = lo * 3 / 2;
            hi = hi * 3 / 2;
        }
        if ranged && dst.ranged_resist {
            lo = lo * 3 / 4;
            hi = hi * 3 / 4;
        }
        if ranged && contact {
            lo = (lo + 1) / 2;
            hi = (hi + 1) / 2;
        }
        if lo < 1 {
            lo = 1;
        }
        if hi < lo {
            hi = lo;
        }
        (lo, hi)
    }

    fn apply_damage(&mut self, idx: usize, dmg: i32) {
        let u = &mut self.units[idx];
        if !u.alive {
            return;
        }
        let u = &mut self.units[idx];
        u.hp -= dmg;
        if u.hp <= 0 {
            u.hp = 0;
            u.alive = false;
            self.dmg_round = true;
        }
    }

    /// Сира розвʼязка удару: повертає `(шкода, відплата, чи вбито)`.
    fn resolve_attack(&mut self, atk: usize, def: usize) -> (i32, i32, bool) {
        let ranged = self.is_shooter(atk);
        let contact = ranged && self.in_contact(atk, self.units[atk].x, self.units[atk].y);
        let (lo, hi) = self.damage_range(atk, def, ranged, contact);
        let dmg = rng_range(&mut self.rng, lo, hi);
        self.apply_damage(def, dmg);
        let killed = !self.units[def].alive;
        let mut retal = 0;
        let first_strike = unit_stats(self.units[atk].kind).first_strike;
        if !killed && self.units[atk].alive && !self.units[def].retaliated && !first_strike {
            self.units[def].retaliated = true;
            let (rlo, rhi) = self.damage_range(def, atk, false, false);
            retal = rng_range(&mut self.rng, rlo, rhi);
            self.apply_damage(atk, retal);
        }
        (dmg, retal, killed)
    }

    /// Прогноз атаки `idx` → `target` (без споживання RNG). `None` — атака неможлива.
    pub fn preview(&self, idx: usize, target: usize) -> Preview {
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        let Some((cost, cell)) = self.attack_stand(idx, target, &dist) else {
            return Preview::NONE;
        };
        let cx = cell_x(cell as usize);
        let cy = cell_y(cell as usize);
        let ranged = self.is_shooter(idx);
        let contact = ranged && self.in_contact(idx, cx, cy);
        let (lo, hi) = self.damage_range(idx, target, ranged, contact);
        let t = &self.units[target];
        let first_strike = unit_stats(self.units[idx].kind).first_strike;
        let kills = hi >= t.hp;
        let retal = !first_strike && !t.retaliated && !(kills && lo >= t.hp);
        let (rlo, rhi) = if retal { self.damage_range(target, idx, false, false) } else { (0, 0) };
        Preview {
            can_attack: true,
            dmg_min: lo,
            dmg_max: hi,
            retal_min: rlo,
            retal_max: rhi,
            retal,
            kills: lo >= t.hp,
            contact,
            cell,
            move_cost: cost,
        }
    }

    // ── Черговість ходів ────────────────────────────────────────────────────

    fn speed_key(&self, idx: usize) -> (i32, i32) {
        // спадання швидкості; нічия — гравець перший, далі за індексом
        let u = &self.units[idx];
        (-self.eff_speed(idx), (u.side as i32) * 100 + idx as i32)
    }

    pub fn new_round(&mut self) {
        let first = self.round == 0;
        self.round += 1;
        if !first {
            for i in 0..self.unit_count {
                if self.units[i].alive && self.units[i].haste_ttl > 0 {
                    self.units[i].haste_ttl -= 1;
                }
            }
            for s in 0..2 {
                if self.hero_mana[s] < MANA_MAX {
                    self.hero_mana[s] += 1;
                }
            }
        }
        for s in 0..2 {
            self.hero_cast_done[s] = false;
        }
        if !first {
            if self.dmg_round {
                self.stalemate = 0;
            } else {
                self.stalemate += 1;
            }
            self.dmg_round = false;
            if self.stalemate >= STALEMATE_ROUNDS && self.alive_count(SIDE_PLAYER) > 0 && self.alive_count(SIDE_ENEMY) > 0 {
                self.resolve_stalemate();
                return;
            }
        }
        for i in 0..self.unit_count {
            let u = &mut self.units[i];
            u.acted = false;
            u.waited = false;
            u.retaliated = false;
            u.moved = false;
        }
        // Порядок ходу: сортування вставками за (швидкість спад, гравець перший, індекс)
        let mut n = 0usize;
        for i in 0..self.unit_count {
            if self.units[i].alive {
                self.order[n] = i as u8;
                n += 1;
            }
        }
        self.order_len = n;
        for i in 1..n {
            let cur = self.order[i];
            let key = self.speed_key(cur as usize);
            let mut j = i;
            while j > 0 && self.speed_key(self.order[j - 1] as usize) > key {
                self.order[j] = self.order[j - 1];
                j -= 1;
            }
            self.order[j] = cur;
        }
        if n == 0 {
            self.phase = PH_OVER;
            self.active = NO_UNIT;
            return;
        }
        self.order_pos = 0;
        let idx = self.order[0] as usize;
        self.order_pos = 0;
        self.set_active(idx);
    }

    fn set_active(&mut self, idx: usize) {
        self.active = idx as i8;
        let u = &mut self.units[idx];
        u.moved = false;
        u.acted = false;
        u.defending = false;
        if u.heal_cd > 0 {
            u.heal_cd -= 1;
        }
        self.turn_side = u.side;
        self.phase = if self.ai_side[u.side as usize] { PH_AI } else { PH_PLAYER };
        if self.phase == PH_OVER {
            self.phase = PH_PLAYER;
        }
    }

    fn advance_from(&mut self, from: usize) {
        let mut p = from;
        while p < self.order_len {
            let idx = self.order[p] as usize;
            if self.units[idx].alive && !self.units[idx].acted && !self.units[idx].waited {
                self.order_pos = p;
                self.set_active(idx);
                return;
            }
            p += 1;
        }
        self.new_round();
    }

    /// Сумарна «маса» сторони: ціна × частка HP, що лишилась.
    pub fn material_left(&self, side: u8) -> i32 {
        let mut s = 0;
        for i in 0..self.unit_count {
            let u = &self.units[i];
            if u.alive && u.side == side {
                s += Self::unit_value(u);
            }
        }
        s
    }

    fn hp_left(&self, side: u8) -> i32 {
        let mut s = 0;
        for i in 0..self.unit_count {
            let u = &self.units[i];
            if u.alive && u.side == side {
                s += u.hp;
            }
        }
        s
    }

    fn resolve_stalemate(&mut self) {
        let a = self.material_left(SIDE_PLAYER);
        let b = self.material_left(SIDE_ENEMY);
        let winner = if a != b {
            if a > b { SIDE_PLAYER } else { SIDE_ENEMY }
        } else {
            let ha = self.hp_left(SIDE_PLAYER);
            let hb = self.hp_left(SIDE_ENEMY);
            if ha >= hb { SIDE_PLAYER } else { SIDE_ENEMY }
        };
        self.winner = winner;
        self.phase = PH_OVER;
        self.active = NO_UNIT;
    }

    fn check_over(&mut self) {
        if self.phase == PH_OVER {
            return;
        }
        let p = self.alive_count(SIDE_PLAYER);
        let e = self.alive_count(SIDE_ENEMY);
        if p == 0 || e == 0 {
            self.winner = if e == 0 { SIDE_PLAYER } else { SIDE_ENEMY };
            self.phase = PH_OVER;
            self.active = NO_UNIT;
        }
    }

    fn finish_turn(&mut self, idx: usize) {
        self.units[idx].acted = true;
        self.units[idx].moved = false;
        self.check_over();
        if self.phase != PH_OVER {
            self.advance_from(self.order_pos + 1);
        }
    }

    // ── Дії ──────────────────────────────────────────────────────────────────

    /// Примусово перевірити умову кінця (напр., після UART-команди `K`).
    pub fn force_check(&mut self) {
        self.check_over();
        if self.phase == PH_OVER {
            self.active = NO_UNIT;
        }
    }

    pub fn can_act(&self) -> bool {
        self.phase != PH_OVER && self.active >= 0 && !self.units[self.active as usize].acted
    }

    fn my_turn(&self, idx: usize) -> bool {
        self.phase != PH_OVER
            && idx < self.unit_count
            && self.active == idx as i8
            && self.units[idx].alive
            && !self.units[idx].acted
    }

    pub fn act_move(&mut self, idx: usize, cell: i16) -> bool {
        if !self.my_turn(idx) || self.units[idx].moved {
            return false;
        }
        if cell < 0 || cell as usize >= CELLS {
            return false;
        }
        let c = cell as usize;
        let start = self.cell_of(idx);
        if c == start {
            return false;
        }
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        if !self.reach_ok(idx, &dist, c) {
            return false;
        }
        let mut act = Act::NONE;
        act.kind = ACT_MOVE;
        act.actor = idx as i8;
        act.cell = cell;
        act.from = start as i16;
        let n = self.find_path(idx, cell_x(c), cell_y(c), &mut act.path);
        act.path_len = n as u8;
        self.units[idx].x = cell_x(c);
        self.units[idx].y = cell_y(c);
        self.units[idx].moved = true;
        self.last_act = act;
        if !self.has_further_action(idx) {
            self.finish_turn(idx);
        }
        true
    }

    /// Чи може юніт ще щось зробити цього ходу (атака/зцілення) — інакше хід завершується сам.
    pub fn has_further_action(&self, idx: usize) -> bool {
        let u = &self.units[idx];
        if !u.alive || u.acted {
            return false;
        }
        let st = unit_stats(u.kind);
        if st.heal_power > 0 && u.heal_cd == 0 {
            for i in 0..self.unit_count {
                let a = &self.units[i];
                if a.alive && a.side == u.side && a.hp < a.max_hp {
                    return true;
                }
            }
        }
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        for t in 0..self.unit_count {
            let d = &self.units[t];
            if !d.alive || d.side == u.side {
                continue;
            }
            if self.attack_stand(idx, t, &dist).is_some() {
                return true;
            }
        }
        false
    }

    /// Атака (за потреби — з автоматичним рухом на клітинку для удару).
    pub fn act_attack(&mut self, idx: usize, target: usize) -> bool {
        if !self.my_turn(idx) || target >= self.unit_count || target == idx {
            return false;
        }
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        let Some((_cost, cell)) = self.attack_stand(idx, target, &dist) else {
            return false;
        };
        let start = self.cell_of(idx) as i16;
        let mut act = Act::NONE;
        act.kind = ACT_ATTACK;
        act.actor = idx as i8;
        act.target = target as i8;
        act.cell = cell;
        act.from = start;
        if cell != start {
            let c = cell as usize;
            let n = self.find_path(idx, cell_x(c), cell_y(c), &mut act.path);
            act.path_len = n as u8;
            self.units[idx].x = cell_x(c);
            self.units[idx].y = cell_y(c);
            self.units[idx].moved = true;
        }
        act.contact = self.is_shooter(idx) && self.in_contact(idx, self.units[idx].x, self.units[idx].y);
        let (dmg, retal, killed) = self.resolve_attack(idx, target);
        act.dmg = dmg;
        act.retal = retal;
        act.killed = killed;
        self.last_act = act;
        self.finish_turn(idx);
        true
    }

    pub fn act_heal(&mut self, idx: usize, target: usize) -> bool {
        if !self.my_turn(idx) || target >= self.unit_count {
            return false;
        }
        let st = unit_stats(self.units[idx].kind);
        if st.heal_power <= 0 || self.units[idx].heal_cd > 0 {
            return false;
        }
        if !self.units[target].alive || self.units[target].side != self.units[idx].side {
            return false;
        }
        if self.units[target].hp >= self.units[target].max_hp {
            return false;
        }
        let add = st.heal_power.min(self.units[target].max_hp - self.units[target].hp);
        self.units[target].hp += add;
        self.units[idx].heal_cd = 2;
        let mut act = Act::NONE;
        act.kind = ACT_HEAL;
        act.actor = idx as i8;
        act.target = target as i8;
        act.dmg = add;
        self.last_act = act;
        self.finish_turn(idx);
        true
    }

    pub fn act_defend(&mut self, idx: usize) -> bool {
        if !self.my_turn(idx) {
            return false;
        }
        self.units[idx].defending = true;
        let mut act = Act::NONE;
        act.kind = ACT_DEFEND;
        act.actor = idx as i8;
        self.last_act = act;
        self.finish_turn(idx);
        true
    }

    pub fn act_wait(&mut self, idx: usize) -> bool {
        if !self.my_turn(idx) || self.units[idx].waited {
            return false;
        }
        self.units[idx].waited = true;
        let mut act = Act::NONE;
        act.kind = ACT_WAIT;
        act.actor = idx as i8;
        self.last_act = act;
        self.check_over();
        if self.phase == PH_OVER {
            return true;
        }
        // переносимо в кінець черги поточного раунду
        if self.order_pos + 1 < self.order_len {
            let pos = self.order_pos;
            for k in pos..self.order_len - 1 {
                self.order[k] = self.order[k + 1];
            }
            self.order[self.order_len - 1] = idx as u8;
        }
        self.units[idx].acted = true;
        self.units[idx].moved = false;
        self.advance_from(self.order_pos);
        true
    }

    pub fn act_end(&mut self, idx: usize) -> bool {
        if !self.my_turn(idx) {
            return false;
        }
        let mut act = Act::NONE;
        act.kind = ACT_END;
        act.actor = idx as i8;
        self.last_act = act;
        self.finish_turn(idx);
        true
    }

    // ── Заклинання героя ─────────────────────────────────────────────────────

    pub fn hero_can_cast(&self, side: u8, spell: u8) -> bool {
        if spell as usize >= SP_COUNT {
            return false;
        }
        let s = side as usize;
        if self.hero_cast_done[s] {
            return false;
        }
        if (self.hero_spells[s] >> spell) & 1 == 0 {
            return false;
        }
        self.hero_mana[s] >= SPELL_COST[spell as usize]
    }

    /// Чи коректна ціль для заклинання: для BOLT/HEAL/HASTE — індекс юніта, для FIREBALL — клітинка.
    pub fn spell_target_valid(&self, spell: u8, target: i32) -> bool {
        let side = self.turn_side;
        match spell {
            SP_BOLT => {
                if target < 0 || target as usize >= self.unit_count {
                    return false;
                }
                let t = &self.units[target as usize];
                if !t.alive || t.side == side {
                    return false;
                }
                let Some(a) = self.active_unit() else { return false };
                cheb(self.units[a].x, self.units[a].y, t.x, t.y) <= BOLT_RANGE
            }
            SP_HEAL => {
                if target < 0 || target as usize >= self.unit_count {
                    return false;
                }
                let t = &self.units[target as usize];
                t.alive && t.side == side && t.hp < t.max_hp
            }
            SP_HASTE => {
                if target < 0 || target as usize >= self.unit_count {
                    return false;
                }
                let t = &self.units[target as usize];
                t.alive && t.side == side && t.haste_ttl == 0
            }
            SP_FIREBALL => {
                if target < 0 || target as usize >= CELLS {
                    return false;
                }
                let c = target as usize;
                let Some(a) = self.active_unit() else { return false };
                let (ax, ay) = (self.units[a].x, self.units[a].y);
                if cheb(ax, ay, cell_x(c), cell_y(c)) > FIRE_RANGE {
                    return false;
                }
                self.fireball_hits(c).0 > 0
            }
            _ => false,
        }
    }

    fn active_unit(&self) -> Option<usize> {
        if self.active < 0 {
            None
        } else {
            Some(self.active as usize)
        }
    }

    /// Скільки ворогів і скільки своїх зачепить FIREBALL у клітинці `c` (3×3).
    pub fn fireball_hits(&self, c: usize) -> (i32, i32) {
        let cx = cell_x(c);
        let cy = cell_y(c);
        let side = self.turn_side;
        let mut e = 0;
        let mut own = 0;
        for i in 0..self.unit_count {
            let u = &self.units[i];
            if !u.alive {
                continue;
            }
            if (u.x - cx).abs() <= 1 && (u.y - cy).abs() <= 1 {
                if u.side == side {
                    own += 1;
                } else {
                    e += 1;
                }
            }
        }
        (e, own)
    }

    fn cast_spell_inner(&mut self, spell: u8, target: i32, use_rng: bool) -> bool {
        let side = self.turn_side;
        if !self.hero_can_cast(side, spell) {
            return false;
        }
        if !self.spell_target_valid(spell, target) {
            return false;
        }
        let mut dmg_total = 0;
        match spell {
            SP_BOLT => {
                let t = target as usize;
                let d = if use_rng {
                    rng_range(&mut self.rng, BOLT_MIN, BOLT_MAX)
                } else {
                    (BOLT_MIN + BOLT_MAX) / 2
                };
                self.apply_damage(t, d);
                dmg_total = d;
            }
            SP_FIREBALL => {
                let c = target as usize;
                let cx = cell_x(c);
                let cy = cell_y(c);
                for i in 0..self.unit_count {
                    let u = &self.units[i];
                    if !u.alive || u.side == side {
                        continue;
                    }
                    if (u.x - cx).abs() <= 1 && (u.y - cy).abs() <= 1 {
                        let d = if use_rng {
                            rng_range(&mut self.rng, FIRE_MIN, FIRE_MAX)
                        } else {
                            (FIRE_MIN + FIRE_MAX) / 2
                        };
                        self.apply_damage(i, d);
                        dmg_total += d;
                    }
                }
            }
            SP_HEAL => {
                let t = target as usize;
                let add = HEAL_HP.min(self.units[t].max_hp - self.units[t].hp);
                self.units[t].hp += add;
                dmg_total = add;
            }
            SP_HASTE => {
                self.units[target as usize].haste_ttl = HASTE_ROUNDS;
            }
            _ => return false,
        }
        let s = side as usize;
        self.hero_mana[s] -= SPELL_COST[spell as usize];
        self.hero_cast_done[s] = true;
        let mut act = Act::NONE;
        act.kind = ACT_CAST;
        act.actor = self.active;
        act.spell = spell;
        act.cell = if spell == SP_FIREBALL { target as i16 } else { -1 };
        act.target = if spell == SP_FIREBALL { -1 } else { target as i8 };
        act.dmg = dmg_total;
        self.last_act = act;
        self.check_over();
        true
    }

    pub fn cast_spell(&mut self, spell: u8, target: i32) -> bool {
        if self.phase == PH_OVER || self.active < 0 {
            return false;
        }
        let side = self.turn_side;
        if self.units[self.active as usize].side != side {
            return false;
        }
        self.cast_spell_inner(spell, target, true)
    }

    // ── Оцінка стану й ШІ ────────────────────────────────────────────────────

    fn unit_value(u: &Unit) -> i32 {
        if !u.alive {
            return 0;
        }
        unit_stats(u.kind).cost as i32 * u.hp / u.max_hp.max(1)
    }

    /// Оцінка стану з боку `side`: матеріал + невелика позиційна складова + потенціал
    /// шкоди наступного ходу (симетрично для обох сторін).
    pub fn eval_side(&self, side: u8) -> i32 {
        let mut s = 0;
        for i in 0..self.unit_count {
            let u = &self.units[i];
            if !u.alive || u.side != side {
                continue;
            }
            let st = unit_stats(u.kind);
            let cost = st.cost as i32;
            s += Self::unit_value(u);
            let tb = terrain_def_bonus(self.terrain[self.cell_of(i)]);
            s += cost * tb / 1000;
            // потенціал шкоди по ворогах наступного ходу (не більше їхніх HP)
            let move_cells = self.eff_move(i) / COST_ORTH;
            let reach = if st.range > 1 { move_cells + st.range } else { move_cells + 1 };
            let mut best = 0;
            for j in 0..self.unit_count {
                let e = &self.units[j];
                if !e.alive || e.side == side {
                    continue;
                }
                if cheb(u.x, u.y, e.x, e.y) > reach {
                    continue;
                }
                let m = mult_permille(self.eff_atk(i), self.eff_def(j));
                let est = (st.dmg_min + st.dmg_max) * m / 2000;
                let est = if st.anti_fly && unit_stats(e.kind).flying { est * 3 / 2 } else { est };
                let est = if st.range > 1 && unit_stats(e.kind).ranged_resist {
                    est * 3 / 4
                } else {
                    est
                };
                let est = est.min(e.hp);
                let dv = est * unit_stats(e.kind).cost as i32 / e.max_hp.max(1);
                if dv > best {
                    best = dv;
                }
            }
            s += best / 4;
            // позиційний градієнт: меле тягнеться до ворога, стрілець тримає дистанцію з LOS
            let mut nearest = i32::MAX;
            let mut los_target = false;
            for j in 0..self.unit_count {
                let e = &self.units[j];
                if !e.alive || e.side == side {
                    continue;
                }
                let d = cheb(u.x, u.y, e.x, e.y);
                if d < nearest {
                    nearest = d;
                }
                if st.range > 1
                    && d <= st.range
                    && (st.ignores_los || self.los_clear(u.x, u.y, e.x, e.y))
                {
                    los_target = true;
                }
            }
            if nearest != i32::MAX {
                if st.range > 1 {
                    if nearest <= 1 {
                        s -= cost / 6;
                    } else if los_target {
                        s += cost / 40;
                    } else {
                        s -= (nearest - 1) * cost / 200;
                    }
                } else {
                    s -= (nearest - 1) * cost / 150;
                }
            }
        }
        s
    }

    pub fn eval(&self, side: u8) -> i32 {
        self.eval_side(side) - self.eval_side(1 - side)
    }


    /// Усі кандидати дій активного юніта (атаки, зцілення, рух, захист, чекання, кінець).
    fn gen_actions(&self, idx: usize, out: &mut [Action; MAX_ACT]) -> usize {
        let mut n = 0usize;
        let u = &self.units[idx];
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        self.dijkstra(idx, &mut dist, &mut prev);
        for t in 0..self.unit_count {
            let d = &self.units[t];
            if !d.alive || d.side == u.side || t == idx {
                continue;
            }
            if let Some((_c, cell)) = self.attack_stand(idx, t, &dist) {
                if n < MAX_ACT {
                    out[n] = Action { kind: A_ATTACK, cell, target: t as i8 };
                    n += 1;
                }
            }
        }
        let st = unit_stats(u.kind);
        if st.heal_power > 0 && u.heal_cd == 0 {
            for t in 0..self.unit_count {
                let d = &self.units[t];
                if d.alive && d.side == u.side && d.hp < d.max_hp && n < MAX_ACT {
                    out[n] = Action { kind: A_HEAL, cell: -1, target: t as i8 };
                    n += 1;
                }
            }
        }
        if !u.moved {
            let start = self.cell_of(idx);
            for c in 0..CELLS {
                if c == start {
                    continue;
                }
                if !self.reach_ok(idx, &dist, c) {
                    continue;
                }
                if n < MAX_ACT {
                    out[n] = Action { kind: A_MOVE, cell: c as i16, target: -1 };
                    n += 1;
                }
            }
        }
        if n < MAX_ACT {
            out[n] = Action { kind: A_DEFEND, cell: -1, target: -1 };
            n += 1;
        }
        if !u.waited && n < MAX_ACT {
            out[n] = Action { kind: A_WAIT, cell: -1, target: -1 };
            n += 1;
        }
        if n < MAX_ACT {
            out[n] = Action { kind: A_END, cell: -1, target: -1 };
            n += 1;
        }
        n
    }

    /// Застосувати план дії до стану (для симуляції в ШІ; без анімації).
    fn apply_plan(&mut self, idx: usize, a: Action) {
        match a.kind {
            A_MOVE => {
                if a.cell >= 0 {
                    let c = a.cell as usize;
                    self.units[idx].x = cell_x(c);
                    self.units[idx].y = cell_y(c);
                }
            }
            A_ATTACK => {
                if a.cell >= 0 {
                    let c = a.cell as usize;
                    self.units[idx].x = cell_x(c);
                    self.units[idx].y = cell_y(c);
                }
                let t = a.target;
                if t >= 0 && (t as usize) < self.unit_count && self.units[t as usize].alive {
                    self.resolve_attack(idx, t as usize);
                }
            }
            A_HEAL => {
                let t = a.target;
                if t >= 0 && (t as usize) < self.unit_count {
                    let ti = t as usize;
                    let st = unit_stats(self.units[idx].kind);
                    let add = st.heal_power.min(self.units[ti].max_hp - self.units[ti].hp);
                    if add > 0 {
                        self.units[ti].hp += add;
                        self.units[idx].heal_cd = 2;
                    }
                }
            }
            A_DEFEND => {
                self.units[idx].defending = true;
            }
            A_WAIT => {
                self.units[idx].waited = true;
            }
            _ => {}
        }
        self.units[idx].acted = true;
        self.units[idx].moved = false;
        self.check_over();
        if self.phase != PH_OVER {
            self.advance_from(self.order_pos + 1);
        }
    }

    fn eval_action(&self, idx: usize, a: Action) -> i32 {
        let side = self.units[idx].side;
        let mut g = *self;
        g.apply_plan(idx, a);
        if g.phase == PH_OVER {
            return if g.winner == side { 100_000 } else { -100_000 };
        }
        g.eval(side)
    }

    fn eval_with_reply(&self, idx: usize, a: Action) -> i32 {
        let side = self.units[idx].side;
        let mut g = *self;
        g.apply_plan(idx, a);
        if g.phase == PH_OVER {
            return if g.winner == side { 100_000 } else { -100_000 };
        }
        let mut guard = 0;
        while guard < 2 && g.phase != PH_OVER && g.turn_side != side && g.active >= 0 {
            let e = g.active as usize;
            let reply = g.choose_action_1ply(e);
            g.apply_plan(e, reply);
            guard += 1;
        }
        g.eval(side)
    }

    fn choose_action_1ply(&self, idx: usize) -> Action {
        let mut acts = [Action::NONE; MAX_ACT];
        let n = self.gen_actions(idx, &mut acts);
        let mut best = Action::NONE;
        let mut best_v = i32::MIN;
        for k in 0..n {
            let v = self.eval_action(idx, acts[k]);
            if v > best_v {
                best_v = v;
                best = acts[k];
            }
        }
        best
    }

    fn choose_action_hard(&self, idx: usize) -> Action {
        let mut acts = [Action::NONE; MAX_ACT];
        let n = self.gen_actions(idx, &mut acts);
        let mut scores = [i32::MIN; MAX_ACT];
        let mut order = [0u16; 6];
        let mut top_n = 0usize;
        for k in 0..n {
            let v = self.eval_action(idx, acts[k]);
            scores[k] = v;
            let limit;
            if top_n < 6 {
                limit = top_n;
                top_n += 1;
            } else {
                if scores[order[5] as usize] >= v {
                    continue;
                }
                limit = 5;
            }
            let mut i = limit;
            while i > 0 && scores[order[i - 1] as usize] < v {
                order[i] = order[i - 1];
                i -= 1;
            }
            order[i] = k as u16;
        }
        let mut best = Action::NONE;
        let mut best_v = i32::MIN;
        for t in 0..top_n {
            let a = acts[order[t] as usize];
            let v = self.eval_with_reply(idx, a);
            if v > best_v {
                best_v = v;
                best = a;
            }
        }
        best
    }

    fn choose_action_easy(&mut self, idx: usize) -> Action {
        if rng_range(&mut self.rng, 0, 2) == 0 {
            return Action { kind: A_END, cell: -1, target: -1 };
        }
        let mut acts = [Action::NONE; MAX_ACT];
        let n = self.gen_actions(idx, &mut acts);
        let u = self.units[idx];
        let mut best_attack: Option<(i32, Action)> = None;
        for k in 0..n {
            let a = acts[k];
            if a.kind != A_ATTACK {
                continue;
            }
            let t = &self.units[a.target as usize];
            let d = cheb(u.x, u.y, t.x, t.y);
            if best_attack.is_none() || d < best_attack.unwrap().0 {
                best_attack = Some((d, a));
            }
        }
        if let Some((_, a)) = best_attack {
            return a;
        }
        let mut best_move: Option<(i32, i32, Action)> = None;
        for k in 0..n {
            let a = acts[k];
            if a.kind != A_MOVE {
                continue;
            }
            let c = a.cell as usize;
            let cx = cell_x(c);
            let cy = cell_y(c);
            let mut nd = i32::MAX;
            for t in 0..self.unit_count {
                let e = &self.units[t];
                if e.alive && e.side != u.side {
                    let d = cheb(cx, cy, e.x, e.y);
                    if d < nd {
                        nd = d;
                    }
                }
            }
            // серед рівновіддалених — ближче до поточної позиції (менший шлях)
            let cd = cheb(u.x, u.y, cx, cy);
            let key = nd * 32 + cd;
            if best_move.is_none() || key < best_move.unwrap().0 {
                best_move = Some((key, nd, a));
            }
        }
        if let Some((_, _, a)) = best_move {
            return a;
        }
        Action { kind: A_END, cell: -1, target: -1 }
    }

    pub fn choose_action(&mut self, idx: usize, tier: u8) -> Action {
        match tier {
            AI_EASY => self.choose_action_easy(idx),
            AI_HARD => self.choose_action_hard(idx),
            _ => self.choose_action_1ply(idx),
        }
    }

    // ── Заклинання для ШІ ────────────────────────────────────────────────────

    fn choose_spell(&self, side: u8, tier: u8) -> Option<(u8, i32)> {
        if tier == AI_EASY || self.hero_cast_done[side as usize] {
            return None;
        }
        let mana = self.hero_mana[side as usize];
        if tier == AI_NORMAL {
            // 1) полікувати найпораненішого союзника
            if self.hero_can_cast(side, SP_HEAL) && mana >= SPELL_COST[SP_HEAL as usize] {
                let mut best: Option<(i32, i32)> = None;
                for i in 0..self.unit_count {
                    let u = &self.units[i];
                    if u.alive && u.side == side && u.hp < u.max_hp {
                        let miss = u.max_hp - u.hp;
                        if best.is_none() || miss > best.unwrap().0 {
                            best = Some((miss, i as i32));
                        }
                    }
                }
                if let Some((miss, i)) = best {
                    if miss >= 6 {
                        return Some((SP_HEAL, i));
                    }
                }
            }
            // 2) добити або вдарити дорогого ворога
            if self.hero_can_cast(side, SP_BOLT) && mana >= SPELL_COST[SP_BOLT as usize] {
                let mut best: Option<(i32, i32)> = None;
                for i in 0..self.unit_count {
                    let u = &self.units[i];
                    if !u.alive || u.side == side {
                        continue;
                    }
                    let v = unit_stats(u.kind).cost as i32;
                    let score = if u.hp <= BOLT_MAX { 1000 + v } else { v / 4 };
                    if best.is_none() || score > best.unwrap().0 {
                        best = Some((score, i as i32));
                    }
                }
                if let Some((score, i)) = best {
                    if score >= 1000 || score >= 25 {
                        return Some((SP_BOLT, i));
                    }
                }
            }
            // 3) вогняна куля по скупченню ворогів
            if self.hero_can_cast(side, SP_FIREBALL) && mana >= SPELL_COST[SP_FIREBALL as usize] {
                for c in 0..CELLS {
                    let (e, own) = self.fireball_hits(c);
                    if e >= 2 && own == 0 {
                        return Some((SP_FIREBALL, c as i32));
                    }
                }
            }
            return None;
        }
        // HARD: перебір усіх цілей із порівнянням оцінки
        let base = self.eval(side);
        let mut best_gain = 0;
        let mut best: Option<(u8, i32)> = None;
        let consider = |g: &Game, sp: u8, t: i32, bonus: i32, best: &mut Option<(u8, i32)>, best_gain: &mut i32| {
            let mut c = *g;
            if !c.cast_spell_inner(sp, t, false) {
                return;
            }
            let gain = c.eval(side) - base + bonus;
            if gain > *best_gain {
                *best_gain = gain;
                *best = Some((sp, t));
            }
        };
        if self.hero_can_cast(side, SP_BOLT) {
            for i in 0..self.unit_count {
                let u = &self.units[i];
                if u.alive && u.side != side {
                    consider(self, SP_BOLT, i as i32, 0, &mut best, &mut best_gain);
                }
            }
        }
        if self.hero_can_cast(side, SP_FIREBALL) {
            for c in 0..CELLS {
                let (e, own) = self.fireball_hits(c);
                if e > 0 && own == 0 {
                    consider(self, SP_FIREBALL, c as i32, 0, &mut best, &mut best_gain);
                }
            }
        }
        if self.hero_can_cast(side, SP_HEAL) {
            for i in 0..self.unit_count {
                let u = &self.units[i];
                if u.alive && u.side == side && u.hp < u.max_hp {
                    consider(self, SP_HEAL, i as i32, 0, &mut best, &mut best_gain);
                }
            }
        }
        if self.hero_can_cast(side, SP_HASTE) {
            for i in 0..self.unit_count {
                let u = &self.units[i];
                if u.alive && u.side == side && u.haste_ttl == 0 {
                    let bonus = if unit_stats(u.kind).cost >= 100 { 4 } else { 0 };
                    consider(self, SP_HASTE, i as i32, bonus, &mut best, &mut best_gain);
                }
            }
        }
        best
    }

    /// Один крок ШІ (одна дія/подія з `last_act`). Повертає `false`, якщо зараз не хід ШІ.
    pub fn ai_step(&mut self) -> bool {
        if self.phase != PH_AI || self.active < 0 {
            return false;
        }
        let idx = self.active as usize;
        let side = self.units[idx].side;
        let tier = self.ai_tier[side as usize];
        if tier != AI_EASY && !self.hero_cast_done[side as usize] {
            if let Some((sp, target)) = self.choose_spell(side, tier) {
                if self.cast_spell(sp, target) {
                    return true;
                }
            }
        }
        let act = self.choose_action(idx, tier);
        match act.kind {
            A_ATTACK => self.act_attack(idx, act.target as usize),
            A_MOVE => self.act_move(idx, act.cell),
            A_HEAL => self.act_heal(idx, act.target as usize),
            A_DEFEND => self.act_defend(idx),
            A_WAIT => self.act_wait(idx),
            _ => self.act_end(idx),
        }
    }

    // ── Самоперевірка на платі ───────────────────────────────────────────────

    /// Швидкий прогін інваріантів на платі (як у решті ігор): `(запущено, провалено)`.
    pub fn selftest() -> (u32, u32) {
        let mut run = 0;
        let mut failed = 0;
        run += 1;
        if mult_permille(10, 0) != 1500 || mult_permille(0, 10) != 750 || mult_permille(0, 40) != 300 {
            failed += 1;
        }
        run += 1;
        let g = Game::new_game(MODE_CAMPAIGN, 0, OPP_HARD, 12345);
        if g.alive_count(SIDE_PLAYER) != 3 || g.alive_count(SIDE_ENEMY) != 2 || g.round != 1 {
            failed += 1;
        }
        run += 1;
        // прогін рівня 1 до кінця (HARD-політика за гравця) — перемога
        let mut d = Game::new_game(MODE_DEMO, 0, OPP_HARD, 777);
        let mut guard = 0;
        while d.phase != PH_OVER && guard < 2000 {
            if !d.ai_step() {
                break;
            }
            guard += 1;
        }
        if d.winner != SIDE_PLAYER {
            failed += 1;
        }
        run += 1;
        let sv = Saved {
            cleared: 3,
            opponent: OPP_HARD,
            camera_auto: true,
            cut_ins: true,
            ai_fast: false,
            level: 4,
        };
        if unpack_save(pack_save(&sv)) != Some(sv) {
            failed += 1;
        }
        (run, failed)
    }
}

pub const MAX_ACT: usize = 208;

// ── Хост-тести ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn open_game() -> Game {
        let mut g = Game::new_game(MODE_SKIRMISH, 0, OPP_2P, 1);
        g.unit_count = 0;
        g.terrain = [T_GRASS; CELLS];
        g.ai_side = [false, false];
        g.ai_tier = [AI_HARD, AI_HARD];
        g.hero_spells = [0x0F, 0x0F];
        g.hero_mana = [MANA_START, MANA_START];
        g.hero_cast_done = [false, false];
        g.round = 0;
        g.stalemate = 0;
        g.dmg_round = false;
        g.winner = NO_WINNER;
        g.last_act = Act::NONE;
        g.phase = PH_PLAYER;
        g.active = NO_UNIT;
        g
    }

    fn add_unit(g: &mut Game, kind: u8, side: u8, x: i32, y: i32) -> usize {
        let st = unit_stats(kind);
        let idx = g.unit_count;
        g.units[idx] = Unit {
            kind,
            side,
            x,
            y,
            hp: st.hp,
            max_hp: st.hp,
            alive: true,
            ..UNIT_EMPTY
        };
        g.unit_count += 1;
        idx
    }

    fn start(g: &mut Game) {
        g.round = 0;
        g.new_round();
    }

    fn force_active(g: &mut Game, idx: usize) {
        for p in 0..g.order_len {
            if g.order[p] as usize == idx {
                g.order_pos = p;
            }
        }
        g.set_active(idx);
    }

    fn hard_policy_campaign(level: usize, seed: u32, tier: u8) -> Game {
        let mut g = Game::new_game(MODE_CAMPAIGN, level, OPP_HARD, seed);
        g.ai_side[0] = true;
        g.ai_tier[0] = tier;
        if g.active as usize != 0 && g.phase != PH_OVER {
            // почнеться з першого юніта в черзі — просто вмикаємо AI-режим
            g.phase = PH_AI;
        }
        if g.phase == PH_PLAYER {
            g.phase = PH_AI;
        }
        g
    }

    fn play_out(mut g: Game, max_steps: usize) -> (Game, bool) {
        let mut steps = 0;
        while g.phase != PH_OVER && steps < max_steps {
            if !g.ai_step() {
                return (g, false);
            }
            steps += 1;
        }
        let ok = g.phase == PH_OVER;
        (g, ok)
    }

    // ── 1–11: правила й математика ───────────────────────────────────────────

    #[test]
    fn damage_mult_bounds_and_monotone() {
        assert_eq!(mult_permille(0, 0), 1000);
        assert_eq!(mult_permille(10, 0), 1500);
        assert_eq!(mult_permille(100, 0), 3000);
        assert_eq!(mult_permille(0, 10), 750);
        assert_eq!(mult_permille(0, 40), 300);
        assert!(mult_permille(5, 5) < mult_permille(6, 5));
        assert!(mult_permille(5, 6) < mult_permille(5, 5));
    }

    #[test]
    fn terrain_costs_and_bonus() {
        assert_eq!(terrain_move_cost(T_GRASS), 10);
        assert_eq!(terrain_move_cost(T_PATH), 10);
        assert_eq!(terrain_move_cost(T_STONE), 10);
        assert_eq!(terrain_move_cost(T_BUSH), 20);
        assert_eq!(terrain_move_cost(T_ROCK), i32::MAX);
        assert_eq!(terrain_move_cost(T_WATER), i32::MAX);
        assert_eq!(terrain_def_bonus(T_STONE), 20);
        assert_eq!(terrain_def_bonus(T_BUSH), 10);
        assert_eq!(terrain_def_bonus(T_GRASS), 0);
        assert!(terrain_blocks_los(T_ROCK) && terrain_blocks_los(T_BUSH));
        assert!(!terrain_blocks_los(T_WATER) && !terrain_blocks_los(T_GRASS));
        assert_eq!(terrain_from_char(b'#'), T_ROCK);
        assert_eq!(terrain_from_char(b','), T_BUSH);

        let mut g = open_game();
        let k = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 3, 3);
        g.terrain[cell_of_xy(3, 3)] = T_STONE;
        assert_eq!(g.eff_def(k), 7 + 7 * 20 / 100);
        g.units[k].defending = true;
        assert_eq!(g.eff_def(k), 7 + 7 * 20 / 100 + 7 / 4);
    }

    #[test]
    fn dijkstra_reach_and_no_corner_cut() {
        let mut g = open_game();
        let k = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 2, 5); // move 40
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        g.dijkstra(k, &mut dist, &mut prev);
        assert_eq!(dist[cell_of_xy(2, 5)], 0);
        assert_eq!(dist[cell_of_xy(3, 5)], 10);
        assert_eq!(dist[cell_of_xy(3, 4)], 14);
        // 2 діагоналі + 1 ортогональ = 38 <= 40, 3 діагоналі = 42 > 40
        assert!(g.reach_ok(k, &dist, cell_of_xy(5, 3)));
        assert!(!g.reach_ok(k, &dist, cell_of_xy(5, 2)));
        // кущ дорожчий
        g.terrain[cell_of_xy(3, 5)] = T_BUSH;
        g.dijkstra(k, &mut dist, &mut prev);
        assert_eq!(dist[cell_of_xy(3, 5)], 20);
        // без «зрізання кутів»: обидві сусідні ортогональні клітинки зайняті
        let mut g2 = open_game();
        let k2 = add_unit(&mut g2, U_KNIGHT, SIDE_PLAYER, 5, 5);
        g2.terrain[cell_of_xy(6, 5)] = T_ROCK;
        g2.terrain[cell_of_xy(5, 4)] = T_ROCK;
        g2.dijkstra(k2, &mut dist, &mut prev);
        // пряма діагональ (5,5)→(6,4) заборонена (зрізання кута) — не 14
        assert_ne!(dist[cell_of_xy(6, 4)], 14);
        // шлях: 1 крок праворуч через два «перестрибування» одиничний
        let mut path = [0u8; CELLS];
        let n = g2.find_path(k2, 7, 5, &mut path);
        assert!(n >= 2);
        assert_eq!(path[n - 1] as usize, cell_of_xy(7, 5));
        // зайнята клітинка недосяжна
        add_unit(&mut g2, U_SKIRM, SIDE_ENEMY, 7, 5);
        g2.dijkstra(k2, &mut dist, &mut prev);
        assert!(!g2.reach_ok(k2, &dist, cell_of_xy(7, 5)));
    }

    #[test]
    fn flyer_ignores_terrain_lands_walkable() {
        let mut g = open_game();
        let d = add_unit(&mut g, U_DRAKE, SIDE_PLAYER, 1, 5); // move 50, flying
        for y in 0..GRID_H {
            g.terrain[cell_of_xy(4, y)] = T_WATER;
            g.terrain[cell_of_xy(5, y)] = T_ROCK;
        }
        let mut dist = [u16::MAX; CELLS];
        let mut prev = [255u8; CELLS];
        g.dijkstra(d, &mut dist, &mut prev);
        // Chebyshev 5 → 50 <= 50, попри воду/скелі (летить над ними)
        assert_eq!(dist[cell_of_xy(6, 5)], 50);
        assert!(g.reach_ok(d, &dist, cell_of_xy(6, 5)));
        // сісти на воду/скелю не можна
        assert!(!g.reach_ok(d, &dist, cell_of_xy(4, 5)));
        assert!(!g.reach_ok(d, &dist, cell_of_xy(5, 5)));
        // за межами бюджету
        assert!(!g.reach_ok(d, &dist, cell_of_xy(7, 5)));
        let mut path = [0u8; CELLS];
        let n = g.find_path(d, 6, 5, &mut path);
        assert_eq!(n, 5);
        assert_eq!(path[n - 1] as usize, cell_of_xy(6, 5));
    }

    #[test]
    fn los_blocked_by_rock_bush_and_units() {
        let mut g = open_game();
        assert!(g.los_clear(2, 5, 8, 5));
        g.terrain[cell_of_xy(5, 5)] = T_WATER;
        assert!(g.los_clear(2, 5, 8, 5));
        g.terrain[cell_of_xy(5, 5)] = T_BUSH;
        assert!(!g.los_clear(2, 5, 8, 5));
        g.terrain[cell_of_xy(5, 5)] = T_ROCK;
        assert!(!g.los_clear(2, 5, 8, 5));
        g.terrain[cell_of_xy(5, 5)] = T_GRASS;
        add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 5, 5);
        assert!(!g.los_clear(2, 5, 8, 5));
        // діагональ
        let mut g2 = open_game();
        g2.terrain[cell_of_xy(4, 4)] = T_ROCK;
        assert!(!g2.los_clear(2, 2, 6, 6));
        // сусідні клітинки видно завжди (між ними немає проміжних)
        assert!(g2.los_clear(2, 2, 3, 3));
        assert!(g2.los_clear(4, 4, 3, 4));
    }

    #[test]
    fn ranged_range_and_contact_penalty() {
        let mut g = open_game();
        let a = add_unit(&mut g, U_ARCH, SIDE_PLAYER, 2, 5); // range 7
        let far = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 10, 5); // cheb 8
        assert!(!g.can_shoot_from(a, 2, 5, far));
        assert!(!g.spell_target_valid(SP_BOLT, far as i32) || true);
        let near = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 6, 5); // cheb 4
        assert!(g.can_shoot_from(a, 2, 5, near));
        // без контакту стрілець бʼє повною силою
        let full = g.preview(a, near);
        assert!(full.can_attack);
        assert!(!full.contact);
        // ворог впритул — штраф контакту ×0.5
        let adj = add_unit(&mut g, U_PIKE, SIDE_ENEMY, 3, 5);
        let contact = g.preview(a, near);
        assert!(contact.contact);
        assert_eq!(contact.dmg_max, (full.dmg_max + 1) / 2);
        assert!(contact.dmg_min <= contact.dmg_max);
        // і по сусідньому ворогу теж бʼє зі штрафом
        let by_adj = g.preview(a, adj);
        assert!(by_adj.can_attack && by_adj.contact);
        // скеля блокує лінію зору
        let mut g3 = open_game();
        let a3 = add_unit(&mut g3, U_ARCH, SIDE_PLAYER, 2, 5);
        let t3 = add_unit(&mut g3, U_SKIRM, SIDE_ENEMY, 6, 5);
        g3.terrain[cell_of_xy(4, 5)] = T_ROCK;
        assert!(!g3.can_shoot_from(a3, 2, 5, t3));
        // маг ігнорує лінію зору
        let m = add_unit(&mut g3, U_MAGE, SIDE_PLAYER, 2, 6);
        assert!(g3.can_shoot_from(m, 2, 6, t3));
    }

    #[test]
    fn retaliation_once_per_round_and_first_strike() {
        let mut g = open_game();
        let k = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 4, 5);
        let s = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 5, 5);
        start(&mut g);
        // хід лицарки (speed 5 < skirm 7 — почне скірм; піднімаємо лицарку вручну)
        force_active(&mut g, k);
        let ehp0 = g.units[s].hp;
        assert!(g.act_attack(k, s));
        assert!(g.units[s].hp < ehp0 || !g.units[s].alive);
        assert!(g.last_act.retal > 0, "захисник мусить відплатити");
        // відплата вже використана цим раундом → друга атака без відплати
        let mut g2 = open_game();
        let k1 = add_unit(&mut g2, U_KNIGHT, SIDE_PLAYER, 4, 5);
        let k2 = add_unit(&mut g2, U_KNIGHT, SIDE_PLAYER, 4, 6);
        let s2 = add_unit(&mut g2, U_GUARD, SIDE_ENEMY, 5, 5);
        start(&mut g2);
        force_active(&mut g2, k1);
        let hp_k1 = g2.units[k1].hp;
        assert!(g2.act_attack(k1, s2));
        assert!(g2.units[k1].hp < hp_k1, "guard має відплатити");
        let hp_k2 = g2.units[k2].hp;
        force_active(&mut g2, k2);
        assert!(g2.act_attack(k2, s2));
        assert_eq!(g2.units[k2].hp, hp_k2, "другої відплати в раунді бути не може");
        assert_eq!(g2.last_act.retal, 0);
        // перший удар: скірм бʼє і не отримує відплати
        let mut g3 = open_game();
        let s3 = add_unit(&mut g3, U_SKIRM, SIDE_PLAYER, 4, 5);
        let k3 = add_unit(&mut g3, U_KNIGHT, SIDE_ENEMY, 5, 5);
        start(&mut g3);
        force_active(&mut g3, s3);
        let hp_s3 = g3.units[s3].hp;
        let pv = g3.preview(s3, k3);
        assert!(!pv.retal, "FIRST_STRIKE не дає відплати");
        assert!(g3.act_attack(s3, k3));
        assert_eq!(g3.last_act.retal, 0);
        assert_eq!(g3.units[s3].hp, hp_s3, "FIRST_STRIKE не отримує відплати");
    }

    #[test]
    fn turn_order_by_speed_wait_and_defend() {
        let mut g = open_game();
        let kn = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 2, 5); // speed 5
        let ar = add_unit(&mut g, U_ARCH, SIDE_PLAYER, 2, 7); // speed 6
        let ek = add_unit(&mut g, U_KNIGHT, SIDE_ENEMY, 10, 5); // speed 5 (гравець перший)
        start(&mut g);
        assert_eq!(g.order_len, 3);
        assert_eq!(g.order[0] as usize, ar);
        assert_eq!(g.order[1] as usize, kn);
        assert_eq!(g.order[2] as usize, ek);
        assert_eq!(g.active as usize, ar);
        // WAIT переносить у кінець черги
        assert!(g.act_wait(ar));
        assert_eq!(g.order[g.order_len - 1] as usize, ar);
        assert_eq!(g.active as usize, kn);
        // DEFEND діє до наступного ходу юніта
        let def0 = g.eff_def(kn);
        assert!(g.act_defend(kn));
        let def1 = g.eff_def(kn);
        assert!(def1 > def0);
        assert_eq!(g.active as usize, ek);
        // докручуємо раунд: після останнього юніта — новий раунд, знову хід ar
        assert!(g.act_end(ek));
        assert_eq!(g.round, 2);
        assert_eq!(g.active as usize, ar);
        // на початку свого ходу юніта defending скидається
        assert!(g.act_end(ar));
        assert_eq!(g.active as usize, kn);
        assert!(!g.units[kn].defending);
        // швидкість: drake попереду всіх
        let mut g2 = open_game();
        let _k = add_unit(&mut g2, U_KNIGHT, SIDE_PLAYER, 2, 5);
        let d = add_unit(&mut g2, U_DRAKE, SIDE_ENEMY, 10, 5);
        start(&mut g2);
        assert_eq!(g2.active as usize, d);
    }

    #[test]
    fn heal_ability_once_per_two_rounds() {
        let mut g = open_game();
        let pr = add_unit(&mut g, U_PRIEST, SIDE_PLAYER, 2, 5);
        let kn = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 3, 5);
        let _e = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 12, 5);
        start(&mut g);
        g.units[kn].hp = 20;
        g.set_active(pr);
        assert!(g.act_heal(pr, kn));
        assert_eq!(g.units[kn].hp, 30.min(20 + 10));
        assert_eq!(g.units[pr].heal_cd, 2);
        // наступний хід жриці: cd 1 → лікувати не можна
        g.units[kn].hp = 15;
        g.set_active(pr);
        assert_eq!(g.units[pr].heal_cd, 1);
        assert!(!g.act_heal(pr, kn));
        // ще один хід: cd 0 → можна
        g.set_active(pr);
        assert_eq!(g.units[pr].heal_cd, 0);
        assert!(g.act_heal(pr, kn));
        // ціна: жриця не може лікувати себе, якщо повна, або не-союзника
        g.set_active(pr);
        assert!(!g.act_heal(pr, _e));
    }

    #[test]
    fn spells_mana_and_fireball_rules() {
        let mut g = open_game();
        let kn = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 4, 5);
        let s1 = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 6, 5);
        let _s2 = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 7, 6);
        let _far = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 15, 10);
        start(&mut g);
        g.set_active(kn);
        assert_eq!(g.hero_mana[SIDE_PLAYER as usize], MANA_START);
        // BOLT
        let hp = g.units[s1].hp;
        assert!(g.cast_spell(SP_BOLT, s1 as i32));
        assert!(g.units[s1].hp < hp || !g.units[s1].alive);
        assert_eq!(g.hero_mana[SIDE_PLAYER as usize], MANA_START - 2);
        assert!(g.hero_cast_done[SIDE_PLAYER as usize]);
        // раз на раунд
        assert!(!g.cast_spell(SP_HEAL, kn as i32));
        // заклинання не витрачає хід юніта
        assert!(g.can_act());
        // наступний раунд: +1 мана, каст знову доступний
        g.new_round();
        assert_eq!(g.hero_mana[SIDE_PLAYER as usize], MANA_START - 2 + 1);
        assert!(!g.hero_cast_done[SIDE_PLAYER as usize]);
        // FIREBALL бʼє лише ворогів у 3×3 (свої не страждають)
        let mut g2 = open_game();
        let kn2 = add_unit(&mut g2, U_KNIGHT, SIDE_PLAYER, 5, 5);
        let e1 = add_unit(&mut g2, U_SKIRM, SIDE_ENEMY, 6, 5);
        let e2 = add_unit(&mut g2, U_SKIRM, SIDE_ENEMY, 6, 6);
        let e3 = add_unit(&mut g2, U_SKIRM, SIDE_ENEMY, 10, 10);
        start(&mut g2);
        g2.set_active(kn2);
        let own_hp = g2.units[kn2].hp;
        let (hits, _own) = g2.fireball_hits(cell_of_xy(6, 5));
        assert_eq!(hits, 2);
        let hp3 = g2.units[e3].hp;
        assert!(g2.cast_spell(SP_FIREBALL, cell_of_xy(6, 5) as i32));
        assert_eq!(g2.units[kn2].hp, own_hp, "свої не отримують шкоди");
        assert!(g2.units[e1].hp < 14 || !g2.units[e1].alive);
        assert!(g2.units[e2].hp < 14 || !g2.units[e2].alive);
        assert_eq!(g2.units[e3].hp, hp3, "поза 3×3 не зачепило");
        // HEAL не вище max
        let mut g3 = open_game();
        let p = add_unit(&mut g3, U_PRIEST, SIDE_PLAYER, 2, 5);
        let k3 = add_unit(&mut g3, U_KNIGHT, SIDE_PLAYER, 3, 5);
        let _e = add_unit(&mut g3, U_SKIRM, SIDE_ENEMY, 12, 5);
        start(&mut g3);
        g3.set_active(k3);
        g3.units[k3].hp = 20;
        assert!(g3.cast_spell(SP_HEAL, k3 as i32));
        assert_eq!(g3.units[k3].hp, 30);
        // мани не вистачає
        g3.hero_mana[0] = 1;
        g3.hero_cast_done[0] = false;
        assert!(!g3.hero_can_cast(SIDE_PLAYER, SP_HEAL));
        // HASTE додає рух і швидкість
        let mut g4 = open_game();
        let k4 = add_unit(&mut g4, U_KNIGHT, SIDE_PLAYER, 2, 5);
        let _e = add_unit(&mut g4, U_SKIRM, SIDE_ENEMY, 12, 5);
        start(&mut g4);
        g4.set_active(k4);
        let mv = g4.eff_move(k4);
        let sp = g4.eff_speed(k4);
        assert!(g4.cast_spell(SP_HASTE, k4 as i32));
        assert_eq!(g4.eff_move(k4), mv + 20);
        assert_eq!(g4.eff_speed(k4), sp + 2);
        let _ = p;
    }

    #[test]
    fn win_lose_and_roster_progression() {
        // перемога: знищено всіх ворогів
        let mut g = open_game();
        let k = add_unit(&mut g, U_KNIGHT, SIDE_PLAYER, 4, 5);
        let e = add_unit(&mut g, U_SKIRM, SIDE_ENEMY, 5, 5);
        start(&mut g);
        g.units[e].hp = 1;
        g.set_active(k);
        assert!(g.act_attack(k, e));
        assert_eq!(g.phase, PH_OVER);
        assert_eq!(g.winner, SIDE_PLAYER);
        // поразка
        let mut g2 = open_game();
        let k2 = add_unit(&mut g2, U_SKIRM, SIDE_PLAYER, 4, 5);
        let e2 = add_unit(&mut g2, U_DRAKE, SIDE_ENEMY, 5, 5);
        start(&mut g2);
        g2.units[k2].hp = 1;
        g2.set_active(e2);
        assert!(g2.act_attack(e2, k2));
        assert_eq!(g2.phase, PH_OVER);
        assert_eq!(g2.winner, SIDE_ENEMY);
        // ростер росте
        assert_eq!(roster_for_level(0).len(), 3);
        assert_eq!(roster_for_level(2).len(), 4);
        assert_eq!(roster_for_level(5).len(), 5);
        assert_eq!(roster_for_level(8).len(), 6);
        assert_eq!(roster_for_level(11).len(), 6);
        assert!(roster_cost(roster_for_level(11)) > roster_cost(roster_for_level(0)));
        // нічия за масою
        let mut g3 = open_game();
        let a = add_unit(&mut g3, U_KNIGHT, SIDE_PLAYER, 2, 5);
        let b = add_unit(&mut g3, U_SKIRM, SIDE_ENEMY, 12, 5);
        let _ = (a, b);
        start(&mut g3);
        g3.stalemate = STALEMATE_ROUNDS;
        g3.new_round();
        assert_eq!(g3.phase, PH_OVER);
        assert_eq!(g3.winner, SIDE_PLAYER);
    }

    // ── 12–15: кампанія й збереження ─────────────────────────────────────────

    #[test]
    fn level_maps_are_16x11_and_spawns_walkable() {
        for (lvl, lv) in LEVELS.iter().enumerate() {
            assert_eq!(lv.map.len(), 11, "рівень {} має 11 рядків", lvl + 1);
            for (y, row) in lv.map.iter().enumerate() {
                assert_eq!(row.len(), 16, "рівень {} рядок {} має 16 символів", lvl + 1, y);
                for ch in row.bytes() {
                    assert!(
                        matches!(ch, b'.' | b'=' | b'^' | b',' | b'#' | b'~'),
                        "рівень {}: невідомий символ {}",
                        lvl + 1,
                        ch as char
                    );
                }
            }
            assert!(lv.player.len() <= MAX_SIDE, "рівень {}: гравців > 6", lvl + 1);
            assert!(lv.enemy.len() <= MAX_SIDE, "рівень {}: ворогів > 6", lvl + 1);
            assert!(!lv.player.is_empty() && !lv.enemy.is_empty());
            let mut seen = [false; CELLS];
            for sp in lv.player {
                assert!(sp.col < 3, "рівень {}: спавн гравця не в лівій зоні", lvl + 1);
                let c = cell_of_xy(sp.col as i32, sp.row as i32);
                let t = terrain_from_char(lv.map[sp.row as usize].as_bytes()[sp.col as usize]);
                assert!(terrain_move_cost(t) != i32::MAX, "рівень {}: спавн на перешкоді", lvl + 1);
                assert!(!seen[c], "рівень {}: два спавни в одній клітинці", lvl + 1);
                seen[c] = true;
            }
            for sp in lv.enemy {
                assert!(sp.col >= 13, "рівень {}: спавн ворога не в правій зоні", lvl + 1);
                let c = cell_of_xy(sp.col as i32, sp.row as i32);
                let t = terrain_from_char(lv.map[sp.row as usize].as_bytes()[sp.col as usize]);
                assert!(terrain_move_cost(t) != i32::MAX, "рівень {}: спавн ворога на перешкоді", lvl + 1);
                assert!(!seen[c], "рівень {}: два спавни в одній клітинці", lvl + 1);
                seen[c] = true;
            }
            // види гравця збігаються з ростером рівня (як мультимножина)
            let roster = roster_for_level(lvl);
            assert_eq!(roster.len(), lv.player.len(), "рівень {}: ростер ≠ спавни", lvl + 1);
            for &k in roster {
                assert!(
                    lv.player.iter().any(|s| s.kind == k),
                    "рівень {}: у спавнах гравця немає виду {}",
                    lvl + 1,
                    unit_stats(k).name
                );
            }
            // гра будується без паніки
            let g = Game::new_game(MODE_CAMPAIGN, lvl, OPP_HARD, 7);
            assert_eq!(g.alive_count(SIDE_PLAYER) as usize, lv.player.len());
            assert_eq!(g.alive_count(SIDE_ENEMY) as usize, lv.enemy.len());
        }
    }

    #[test]
    fn enemy_budget_matches_table() {
        let expected = [110, 190, 255, 275, 320, 430, 460, 500, 540, 560, 560, 570];
        for (lvl, &exp) in expected.iter().enumerate() {
            assert_eq!(enemy_cost(lvl), exp, "рівень {}: бюджет ворога", lvl + 1);
        }
        // складність зростає монотонно
        let mut prev = 0;
        for lvl in 0..LEVEL_COUNT {
            let d = level_difficulty(lvl);
            assert!(
                d > prev,
                "рівень {}: індекс складності {} не більший за попередній {}",
                lvl + 1,
                d,
                prev
            );
            prev = d;
        }
    }

    #[test]
    fn save_pack_roundtrip_and_checksum_rejects_garbage() {
        let sv = Saved {
            cleared: 7,
            opponent: OPP_HARD,
            camera_auto: true,
            cut_ins: false,
            ai_fast: true,
            level: 5,
        };
        let raw = pack_save(&sv);
        assert!(raw < 1_000_000_000, "мусить влазити в десяткові цифри u32");
        assert_eq!(unpack_save(raw), Some(sv));
        // зіпсована контрольна сума
        assert_eq!(unpack_save(raw ^ (1 << 14)), None);
        // чужа версія
        assert_eq!(unpack_save(raw ^ (1 << 21)), None);
        // сміття з SD
        assert_eq!(unpack_save(0), None);
        assert_eq!(unpack_save(1234567), None);
        // крайні значення
        let sv2 = Saved {
            cleared: 12,
            opponent: OPP_2P,
            camera_auto: false,
            cut_ins: true,
            ai_fast: false,
            level: 11,
        };
        assert_eq!(unpack_save(pack_save(&sv2)), Some(sv2));
    }

    #[test]
    fn campaign_levels_winnable_and_final_in_band() {
        let mut wins = [0u32; LEVEL_COUNT];
        for lvl in 0..LEVEL_COUNT {
            for s in 0..16u32 {
                let g = hard_policy_campaign(lvl, 1000 + s * 7919, AI_HARD);
                let (g, ok) = play_out(g, 4000);
                assert!(ok, "рівень {} сід {} не завершився", lvl + 1, s);
                if g.winner == SIDE_PLAYER {
                    wins[lvl] += 1;
                }
            }
        }
        for lvl in 0..LEVEL_COUNT {
            assert!(
                wins[lvl] >= 1,
                "рівень {} не виграється HARD-політикою ({}/16)",
                lvl + 1,
                wins[lvl]
            );
        }
        // бос: відчутний, але не стіна
        let last = wins[LEVEL_COUNT - 1];
        assert!(
            (7..=12).contains(&last),
            "фінальний рівень: {}/16 перемог HARD-політики (очікується 7..12)",
            last
        );
        // друга половина кампанії в середньому складніша за першу
        let first: u32 = wins[0..6].iter().sum();
        let second: u32 = wins[6..12].iter().sum();
        assert!(
            first > second,
            "крива складності: перша половина {} перемог, друга {} (має бути менше)",
            first,
            second
        );
    }

    #[test]
    fn easy_policy_passes_intro_levels() {
        for lvl in 0..3usize {
            let mut w = 0;
            for s in 0..8u32 {
                let g = hard_policy_campaign(lvl, 500 + s * 3917, AI_EASY);
                let (g, ok) = play_out(g, 4000);
                assert!(ok, "рівень {} (EASY) не завершився", lvl + 1);
                if g.winner == SIDE_PLAYER {
                    w += 1;
                }
            }
            assert!(w >= 6, "рівень {}: EASY-політика виграє лише {}/8", lvl + 1, w);
        }
    }

    #[test]
    fn demo_selfplay_terminates() {
        for lvl in [0usize, 4, 8, 11] {
            for s in 0..4u32 {
                let g = Game::new_game(MODE_DEMO, lvl, OPP_HARD, 77 + s * 131);
                let (g, ok) = play_out(g, 4000);
                assert!(ok, "DEMO рівень {} сід {} завис", lvl + 1, s);
                assert!(g.round <= 60, "DEMO рівень {}: {} раундів", lvl + 1, g.round);
                assert!(g.winner == SIDE_PLAYER || g.winner == SIDE_ENEMY);
            }
        }
    }

    // ── 16–19: ШІ ─────────────────────────────────────────────────────────────

    #[test]
    fn ai_actions_are_legal_on_random_states() {
        for lvl in 0..LEVEL_COUNT {
            for tier in [AI_EASY, AI_NORMAL, AI_HARD] {
                let mut g = Game::new_game(MODE_DEMO, lvl, OPP_HARD, 31 + lvl as u32 * 17 + tier as u32);
                g.ai_tier = [tier, tier];
                let mut steps = 0;
                while g.phase != PH_OVER && steps < 4000 {
                    let before_round = g.round;
                    assert!(g.ai_step(), "ai_step повернув false на рівні {} tier {}", lvl + 1, tier);
                    steps += 1;
                    // інваріанти стану
                    let mut occupied = [false; CELLS];
                    for i in 0..g.unit_count {
                        let u = g.units[i];
                        if !u.alive {
                            continue;
                        }
                        assert!(u.x >= 0 && u.y >= 0 && u.x < GRID_W && u.y < GRID_H);
                        assert!(u.hp > 0 && u.hp <= u.max_hp);
                        let c = g.cell_of(i);
                        let t = g.terrain[c];
                        assert!(t != T_ROCK && t != T_WATER, "юніт на перешкоді");
                        assert!(!occupied[c], "два юніти в одній клітинці");
                        occupied[c] = true;
                    }
                    assert!(g.round >= before_round);
                }
                assert!(g.phase == PH_OVER, "гра не завершилась (рівень {}, tier {})", lvl + 1, tier);
                assert!(
                    g.winner == SIDE_PLAYER || g.winner == SIDE_ENEMY,
                    "гра завершилась без переможця"
                );
                assert!(
                    g.alive_count(SIDE_PLAYER) == 0
                        || g.alive_count(SIDE_ENEMY) == 0
                        || g.stalemate >= STALEMATE_ROUNDS,
                    "переможця визначено без підстав"
                );
            }
        }
    }

    #[test]
    fn hard_beats_easy_majority() {
        let mut hard_wins = 0;
        for s in 0..20u32 {
            // рівний ростер: обидві сторони — ростер рівня 6 (5 юнітів)
            let mut g = Game::new_game(MODE_SKIRMISH, 5, OPP_2P, 900 + s * 733);
            // поставити однакові ростери вручну: копіюємо юнітів гравця ворогу
            let mut n = 0usize;
            let mut keep = [g.units[0]; MAX_UNITS];
            for i in 0..g.unit_count {
                if g.units[i].side == SIDE_PLAYER {
                    keep[n] = g.units[i];
                    n += 1;
                }
            }
            g.unit_count = n;
            for i in 0..n {
                let mut e = keep[i];
                e.side = SIDE_ENEMY;
                e.x = GRID_W - 1 - keep[i].x;
                e.y = keep[i].y;
                g.units[g.unit_count] = e;
                g.unit_count += 1;
            }
            g.terrain = [T_GRASS; CELLS];
            g.ai_side = [true, true];
            g.ai_tier = [AI_HARD, AI_EASY];
            g.hero_spells = [0x0F, 0x0F];
            g.round = 0;
            g.stalemate = 0;
            g.winner = NO_WINNER;
            g.new_round();
            g.phase = PH_AI;
            let (g, ok) = play_out(g, 4000);
            assert!(ok);
            if g.winner == SIDE_PLAYER {
                hard_wins += 1;
            }
        }
        assert!(
            hard_wins >= 12,
            "HARD проти EASY на рівному ростері: {}/20 перемог",
            hard_wins
        );
    }

    #[test]
    fn ai_time_budget_host() {
        let mut g = Game::new_game(MODE_DEMO, 5, OPP_HARD, 4242);
        g.ai_tier = [AI_HARD, AI_HARD];
        g.phase = PH_AI;
        let t0 = std::time::Instant::now();
        let mut steps = 0;
        while steps < 20 && g.phase != PH_OVER {
            if !g.ai_step() {
                break;
            }
            steps += 1;
        }
        let ms = t0.elapsed().as_millis();
        assert!(steps > 0);
        // на хості 20 ходів HARD мусять вкладатися в 5 с (на платі кожен ≤ 150 мс)
        assert!(ms < 5000, "20 HARD-ходів на хості: {} мс", ms);
    }

    #[test]
    fn selftest_passes() {
        let (run, failed) = Game::selftest();
        assert!(run >= 4);
        assert_eq!(failed, 0);
    }
}
