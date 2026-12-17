//! Постійне сховище облікових даних Wi-Fi у розділі `nvs` (`0x9000`, 20 KB).
//!
//! Формат — компактний запис у двох 4-КБ секторах (A/B): кожне збереження пише в
//! інший сектор із новим `generation`, тому обрив живлення посеред запису лишає попередню
//! копію цілою. Запис захищений CRC32.
//!
//! Якщо в eFuse (`BLOCK_KEY0`) спалено ключ із purpose `HMAC_UP`, ключ AES-128
//! виводиться через апаратний HMAC (`HMAC-SHA256(eFuseKey, DOMAIN)`) і весь
//! payload (SSID + паролі) шифрується AES-CTR із випадковим nonce. Сам ключ із
//! eFuse прочитати неможливо — він доступний лише HMAC-периферії.

use cyd_c5_common::{crc::crc32_update, sd::WifiCfg};
use cyd_c5_common::board::CryptoPeripherals;
use esp_hal::{aes::Aes, rng::Rng};
use esp_storage::FlashStorage;

pub const MAX_SAVED_NETS: usize = 32;

const HEADER_SIZE: usize = 32;
const ENTRY_SIZE: usize = 98; // 1+1 + 32 ssid + 64 pass
const MAX_RECORD: usize = HEADER_SIZE + MAX_SAVED_NETS * ENTRY_SIZE; // 3168

const MAGIC: [u8; 4] = *b"CYW1";
const VERSION: u8 = 2;
const FLAG_AUTO: u8 = 1;
const FLAG_ENC: u8 = 2;

/// Перші два сектори розділу `nvs` (0x9000..0xE000, згідно з partitions.csv).
const SECTOR_A: u32 = 0x9000;
const SECTOR_B: u32 = 0xA000;
const NVS_END: u32 = 0xE000;
const SECTOR_SIZE: u32 = 4096;

/// Прибирає чужі дані ESP-IDF NVS з усіх п'яти секторів розділу, крім наших
/// валідних записів (`CYW1`): у першому завантаженні там могли лишитися відкриті
/// SSID/паролі з попередньої C-прошивки.
fn wipe_legacy_nvs(flash: &mut FlashStorage<'_>) {
    let mut off = SECTOR_A;
    while off < NVS_END {
        let mut magic = [0u8; 4];
        if flash.read_nor(off, &mut magic).is_ok() && magic != [0xFF; 4] && magic != MAGIC {
            let _ = flash.erase(off, off + SECTOR_SIZE);
        }
        off += SECTOR_SIZE;
    }
}

/// Повідомлення KDF: зміна рядка зробить старі сховища нечитабельними.
const KDF_DOMAIN: &[u8] = b"nm-cyd-c5-wifi-credential-key-v1";

#[repr(C, align(4))]
struct RecBuf([u8; MAX_RECORD]);

/// Збережені мережі Wi-Fi (у RAM; на флеш пише [`save`], читає [`load`]).
pub struct SavedStore {
    nets: [Option<WifiCfg>; MAX_SAVED_NETS],
    count: usize,
    auto_connect: bool,
    generation: u32,
    /// Індекс сектора з найновішим валідним записом (0/1; 2 — ще нічого не писали).
    active: u8,
    /// Потрібно перезаписати сховище (наприклад, старий plaintext-запис після появи ключа).
    upgrade: bool,
}

impl SavedStore {
    pub fn new() -> Self {
        Self {
            nets: [None; MAX_SAVED_NETS],
            count: 0,
            auto_connect: true,
            generation: 0,
            active: 2,
            upgrade: false,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn auto_connect(&self) -> bool {
        self.auto_connect
    }

    pub fn set_auto_connect(&mut self, on: bool) {
        self.auto_connect = on;
    }

    pub fn net(&self, idx: usize) -> Option<WifiCfg> {
        if idx < self.count {
            self.nets[idx]
        } else {
            None
        }
    }

    pub fn find(&self, ssid: &[u8]) -> Option<WifiCfg> {
        (0..self.count).find_map(|i| {
            self.nets[i].filter(|c| c.ssid_bytes() == ssid)
        })
    }

    pub fn has(&self, ssid: &[u8]) -> bool {
        self.find(ssid).is_some()
    }

    /// Додає мережу або оновлює пароль наявної. `true`, якщо щось змінилося.
    pub fn upsert(&mut self, cfg: WifiCfg) -> bool {
        for i in 0..self.count {
            if let Some(cur) = self.nets[i]
                && cur.ssid_bytes() == cfg.ssid_bytes()
            {
                if cur == cfg {
                    return false;
                }
                self.nets[i] = Some(cfg);
                return true;
            }
        }
        if self.count >= MAX_SAVED_NETS {
            return false;
        }
        self.nets[self.count] = Some(cfg);
        self.count += 1;
        true
    }

    /// Видаляє мережу за SSID. `true`, якщо вона була збережена.
    pub fn remove(&mut self, ssid: &[u8]) -> bool {
        let Some(pos) = (0..self.count).find(|&i| {
            self.nets[i].is_some_and(|c| c.ssid_bytes() == ssid)
        }) else {
            return false;
        };
        for i in pos..self.count - 1 {
            self.nets[i] = self.nets[i + 1];
        }
        self.count -= 1;
        self.nets[self.count] = None;
        true
    }

    pub fn needs_upgrade(&self) -> bool {
        self.upgrade
    }
}

impl Default for SavedStore {
    fn default() -> Self {
        Self::new()
    }
}

/// AES/HMAC-контекст для шифруванняpayload'у облікових даних.
pub struct StoreCrypto<'d> {
    aes: Aes<'d>,
    key: Option<[u8; 16]>,
}

impl<'d> StoreCrypto<'d> {
    /// Ініціалізує HMAC з eFuse-ключем `BLOCK_KEY0` (purpose `HMAC_UP`) і виводить
    /// AES-128 ключ. Якщо ключ не спалений/не той purpose — працює plaintext-режим.
    pub fn new(crypto: CryptoPeripherals) -> Self {
        let key = derive_key(crypto.hmac, crypto.pcr, crypto.keymng);
        Self {
            aes: Aes::new(crypto.aes),
            key,
        }
    }

    pub fn enabled(&self) -> bool {
        self.key.is_some()
    }

    fn ctr_xor(&mut self, nonce: &[u8; 16], data: &mut [u8]) {
        let Some(key) = self.key else {
            return;
        };
        let mut ctr = *nonce;
        for chunk in data.chunks_mut(16) {
            let mut block = ctr;
            self.aes.encrypt(&mut block, key);
            for (b, k) in chunk.iter_mut().zip(block.iter()) {
                *b ^= *k;
            }
            let n = u64::from_be_bytes(ctr[8..16].try_into().unwrap()).wrapping_add(1);
            ctr[8..16].copy_from_slice(&n.to_be_bytes());
        }
    }
}

/// Мінімальний драйвер апаратного HMAC-SHA256 для ESP32-C5 (esp-hal 1.2 ще не має
/// `hmac` для C5): повертає `HMAC(eFuse[BLOCK_KEY0], KDF_DOMAIN)` або `None`, якщо
/// ключ не спалений / має інший purpose. Послідовність регістрів відповідає
/// ESP-IDF `esp_hmac_calculate` + `hmac_ll` (один 512-бітний блок).
fn derive_key(
    hmac_tok: esp_hal::peripherals::HMAC<'static>,
    pcr_tok: esp_hal::peripherals::PCR<'static>,
    keymng_tok: esp_hal::peripherals::KEYMNG<'static>,
) -> Option<[u8; 16]> {
    let pcr = pcr_tok.register_block();
    let km = keymng_tok.register_block();
    let h = hmac_tok.register_block();

    // Key Manager: живлення/такт без скидання (не збивати XTS-AES flash-ключ) і
    // HMAC_KEY -> eFuse (біт 2 у KEYMNG_STATIC).
    pcr.km_pd_ctrl().modify(|_, w| {
        w.km_mem_force_pd().clear_bit();
        w.km_mem_force_pu().set_bit();
        w
    });
    pcr.km_conf().modify(|_, w| {
        w.km_rst_en().clear_bit();
        w.km_clk_en().set_bit();
        w
    });
    while !pcr.km_conf().read().km_ready().bit_is_set() {}
    km.static_().modify(|r, w| unsafe {
        w.use_efuse_key().bits(r.use_efuse_key().bits() | 0b100);
        w
    });

    // Такти + скидання HMAC/SHA.
    pcr.sha_conf().modify(|_, w| {
        w.sha_rst_en().set_bit();
        w.sha_clk_en().set_bit();
        w
    });
    pcr.sha_conf().modify(|_, w| {
        w.sha_rst_en().clear_bit();
        w
    });
    pcr.hmac_conf().modify(|_, w| {
        w.hmac_rst_en().set_bit();
        w.hmac_clk_en().set_bit();
        w
    });
    pcr.hmac_conf().modify(|_, w| {
        w.hmac_rst_en().clear_bit();
        w
    });
    while !pcr.hmac_conf().read().hmac_ready().bit_is_set() {}

    let wait_idle = || {
        while h.query_busy().read().busy_state().bit_is_set() {}
    };

    wait_idle();
    h.set_start().write(|w| w.set_start().set_bit());

    wait_idle();
    // HMAC_UP = 8, ключ BLOCK_KEY0 -> id 0.
    h.set_para_purpose().write(|w| unsafe { w.purpose_set().bits(8) });
    h.set_para_key().write(|w| unsafe { w.key_set().bits(0) });
    h.set_para_finish().write(|w| w.set_para_end().set_bit());
    wait_idle();
    if h.query_error().read().query_check().bit_is_set() {
        // Ключ не спалений або purpose інший — plaintext-режим.
        h.set_result_finish().write(|w| w.set_result_end().set_bit());
        return None;
    }

    // Один 512-бітний блок: message + 0x80 + нулі + довжина (біти + 512
    // для внутрішнього ключового блоку HMAC).
    let mut block = [0u8; 64];
    block[..KDF_DOMAIN.len()].copy_from_slice(KDF_DOMAIN);
    block[KDF_DOMAIN.len()] = 0x80;
    let bit_len = ((KDF_DOMAIN.len() as u64 * 8) + 512).to_be_bytes();
    block[56..64].copy_from_slice(&bit_len);
    wait_idle();
    for i in 0..16 {
        let word = u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        h.wr_message_mem(i).write(|w| unsafe { w.bits(word) });
    }
    h.set_message_one().write(|w| w.set_text_one().set_bit());
    wait_idle();
    h.one_block().write(|w| w.set_one_block().set_bit());
    wait_idle();

    let mut out = [0u8; 32];
    for i in 0..8 {
        let word = h.rd_result_mem(i).read().bits();
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    h.set_result_finish().write(|w| w.set_result_end().set_bit());
    wait_idle();

    let mut k = [0u8; 16];
    k.copy_from_slice(&out[..16]);
    Some(k)
}

impl Drop for StoreCrypto<'_> {
    fn drop(&mut self) {
        if let Some(k) = &mut self.key {
            for b in k.iter_mut() {
                unsafe { core::ptr::write_volatile(b, 0) };
            }
        }
    }
}

fn write_u32_le(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

fn encode(
    store: &SavedStore,
    generation: u32,
    encrypted: bool,
    nonce: &[u8; 16],
    out: &mut [u8],
) -> usize {
    let len = HEADER_SIZE + store.count * ENTRY_SIZE;
    out.fill(0);
    out[0..4].copy_from_slice(&MAGIC);
    out[4] = VERSION;
    out[5] = (if store.auto_connect { FLAG_AUTO } else { 0 })
        | (if encrypted { FLAG_ENC } else { 0 });
    out[6] = store.count as u8;
    out[7] = 0;
    write_u32_le(out, 8, generation);
    write_u32_le(out, 12, 0);
    if encrypted {
        out[16..32].copy_from_slice(nonce);
    }
    for i in 0..store.count {
        let Some(cfg) = store.nets[i] else {
            continue;
        };
        let off = HEADER_SIZE + i * ENTRY_SIZE;
        let ssid = cfg.ssid_bytes();
        let pass = cfg.pass_bytes();
        out[off] = ssid.len() as u8;
        out[off + 1] = pass.len() as u8;
        out[off + 2..off + 2 + ssid.len()].copy_from_slice(ssid);
        out[off + 34..off + 34 + pass.len()].copy_from_slice(pass);
    }
    len
}

fn seal(crypto: &mut StoreCrypto<'_>, encrypted: bool, nonce: &[u8; 16], buf: &mut [u8], len: usize) {
    if encrypted {
        crypto.ctr_xor(nonce, &mut buf[HEADER_SIZE..len]);
    }
    let crc = crc32_update(crc32_update(0, &buf[..12]), &buf[16..len]);
    write_u32_le(buf, 12, crc);
}

fn decode_sector(
    flash: &mut FlashStorage<'_>,
    sector: u8,
    crypto: &mut StoreCrypto<'_>,
) -> Option<SavedStore> {
    let off = if sector == 0 { SECTOR_A } else { SECTOR_B };
    let mut buf = RecBuf([0u8; MAX_RECORD]);
    flash.read_nor(off, &mut buf.0).ok()?;
    let b = &mut buf.0;

    if b[0..4] != MAGIC || b[4] != VERSION {
        return None;
    }
    let flags = b[5];
    if flags & !(FLAG_AUTO | FLAG_ENC) != 0 {
        return None;
    }
    let count = b[6] as usize;
    if count > MAX_SAVED_NETS {
        return None;
    }
    let encrypted = flags & FLAG_ENC != 0;
    if encrypted && !crypto.enabled() {
        return None;
    }
    let len = HEADER_SIZE + count * ENTRY_SIZE;
    let crc = read_u32_le(b, 12);
    let calc = crc32_update(crc32_update(0, &b[..12]), &b[16..len]);
    if crc != calc {
        return None;
    }
    let mut nonce = [0u8; 16];
    if encrypted {
        nonce.copy_from_slice(&b[16..32]);
        crypto.ctr_xor(&nonce, &mut b[HEADER_SIZE..len]);
    }

    let mut store = SavedStore::new();
    store.auto_connect = flags & FLAG_AUTO != 0;
    store.generation = read_u32_le(b, 8);
    store.active = sector;
    store.upgrade = !encrypted && crypto.enabled();
    for i in 0..count {
        let off = HEADER_SIZE + i * ENTRY_SIZE;
        let sl = b[off] as usize;
        let pl = b[off + 1] as usize;
        if sl == 0 || sl > 32 || pl > 64 {
            return None;
        }
        let cfg = WifiCfg::new(
            &b[off + 2..off + 2 + sl],
            &b[off + 34..off + 34 + pl],
        )?;
        store.nets[i] = Some(cfg);
    }
    store.count = count;
    Some(store)
}

/// Читає сховище з NVS (новий із двох валідних секторів).
///
/// Після вибору актуального запису протилежний сектор стирається: там могли
/// лишитися старі дані (напр. plaintext-запис до спалення ключа або давній
/// пароль після `FORGET`). Одна жива копія + перевірка запису перед стиранням
/// зберігають атомарність: обрив живлення під час запису лишає попередню копію.
pub fn load(flash: &mut FlashStorage<'_>, crypto: &mut StoreCrypto<'_>) -> SavedStore {
    wipe_legacy_nvs(flash);
    let a = decode_sector(flash, 0, crypto);
    let b = decode_sector(flash, 1, crypto);
    let (chosen, active) = match (a, b) {
        (Some(a), Some(b)) => {
            if b.generation.wrapping_sub(a.generation) as i32 > 0 {
                (Some(b), 1u8)
            } else {
                (Some(a), 0u8)
            }
        }
        (Some(a), None) => (Some(a), 0),
        (None, Some(b)) => (Some(b), 1),
        (None, None) => (None, 0),
    };
    if chosen.is_some() {
        let other_off = if active == 0 { SECTOR_B } else { SECTOR_A };
        let mut w = [0u8; 4];
        if flash.read_nor(other_off, &mut w).is_ok() && w != [0xFF; 4] {
            let _ = flash.erase(other_off, other_off + SECTOR_SIZE);
        }
    }
    chosen.unwrap_or_else(SavedStore::new)
}

/// Записує сховище в NVS (у протилежний сектор, з новим `generation`).
pub fn save(
    flash: &mut FlashStorage<'_>,
    crypto: &mut StoreCrypto<'_>,
    store: &mut SavedStore,
    rng: &mut Rng,
) -> bool {
    let next_gen = store.generation.wrapping_add(1);
    let target = match store.active {
        0 => 1,
        1 => 0,
        _ => 0,
    };
    let off = if target == 0 { SECTOR_A } else { SECTOR_B };
    let encrypted = crypto.enabled();
    let mut nonce = [0u8; 16];
    if encrypted {
        rng.read(&mut nonce);
    }
    let len = HEADER_SIZE + store.count * ENTRY_SIZE;
    let aligned = (len + 3) & !3;
    let mut buf = RecBuf([0xFFu8; MAX_RECORD]);
    encode(store, next_gen, encrypted, &nonce, &mut buf.0[..aligned]);
    seal(crypto, encrypted, &nonce, &mut buf.0, len);

    if flash.erase(off, off + SECTOR_SIZE).is_err() {
        return false;
    }
    if flash.write_nor(off, &buf.0[..aligned]).is_err() {
        return false;
    }
    // Перевірка запису перед стиранням старої копії (атомарність A/B).
    let mut check = RecBuf([0u8; MAX_RECORD]);
    if flash.read_nor(off, &mut check.0).is_err() || check.0[..aligned] != buf.0[..aligned] {
        return false;
    }
    if store.active != 2 {
        let old_off = if store.active == 0 { SECTOR_A } else { SECTOR_B };
        let _ = flash.erase(old_off, old_off + SECTOR_SIZE);
    }
    store.generation = next_gen;
    store.active = target;
    store.upgrade = false;
    true
}
