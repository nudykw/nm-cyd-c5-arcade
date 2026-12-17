# AGENTS.md — `nm-cyd-c5-arcade` (Rust, ESP32-C5)

Інструкція для агентів (і людей), які змінюють цей репозиторій. Опис проєкту для користувача —
[`README.md`](README.md); залізо й розпіновка — [`docs/HARDWARE.md`](docs/HARDWARE.md).

| | |
|---|---|
| що це | Cargo-workspace: **GameLauncher** у `factory` (меню ігор + **Wi-Fi 2.4/5 ГГц**) + **16 ігор**, що вантажаться з `SD:/GAMES/*.BIN` в `ota_0` |
| плата | **NM-CYD-C5** — ESP32-C5 (RV32IMAC, 240 MHz, **без FPU**), 16 MB флеш, 8 MB PSRAM, ST7789 320×240, XPT2046, microSD |
| порт | `/dev/ttyUSB0` (CH340). `ttyACM0` (native USB) на цій платі **не працює** |
| мова | документація й коментарі — **українська**; ідентифікатори коду — англійська. Інші мови не додавати |

> **Правило актуальності (обовʼязкове):** `AGENTS.md` (цей файл) і `README.md` — живі документи.
> Будь-яка зміна, що додає/прибирає гру, змінює команди збірки/прошивки, інваріанти, розкладку,
> кількість ігор, збереження чи публічні команди UART, **мусить у тому самому коміті** оновити
> обидва файли (лічильники «N ігор», таблицю ігор у `README.md` §4, розкладку й чек-ліст тут).
> Застаріле число або рядок у цих файлах — це баг, а не «потім допишемо».
> Повний чек-ліст синхронізації — скіл `.agents/skills/nm-cyd-docs-sync/SKILL.md`.

---

## 0. Скіли проєкту (`.agents/skills/`)

Покрокові процедури для типових задач винесені з цього файлу в проєктні скіли (вантажаться за
потребою, тому не займають контекст постійно). Інваріанти нижче лишаються тут і діють завжди.

| скіл | коли брати |
|---|---|
| `nm-cyd-add-game` | додати нову гру (крейт, `build-all`/`pack-sd`/`test-host`, `KNOWN_GAMES`, іконка, рекорди, документи) |
| `nm-cyd-hardware-run` | зібрати, прошити, зняти екран, розібрати збій на `/dev/ttyUSB0` |
| `nm-cyd-wifi-ota` | зміни в `cyd-c5-wifi`, Wi-Fi-екран, OTA з GitHub Releases, зависання мережі |
| `nm-cyd-docs-sync` | оновити документацію перед комітом (лічильники, розкладка, CHANGELOG, GitHub About) |
| `nm-cyd-release` | випустити реліз: бамп версії, CHANGELOG, тег `vX.Y.Z`, ассети, перевірка Latest/About |

Довідники: `README.md` (людині), `docs/HARDWARE.md` (залізо), `docs/WIFI.md` (Wi-Fi/OTA),
`docs/PLAN-<GAME>.md` (план конкретної гри).

---

## 1. Встановлення інструментів (з нуля)

Потрібні **лише** Rust-тулчейн і `espflash`. ESP-IDF, PlatformIO, Python-пакети — **не потрібні**
(`python3` використовується тільки для stdlib-скриптів у `tools/`).

```bash
# Arch Linux ARM64
sudo pacman -S --needed base-devel git python3 espflash

# Rust (якщо ще немає rustup)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
rustup target add riscv32imac-unknown-none-elf   # ціль ESP32-C5
rustup component add rust-src                    # потрібен для build-std (core)

# доступ до послідовного порту
sudo usermod -aG uucp "$USER"                    # після цього — релогін
```

Варіанти `espflash`: `pacman -S espflash` (швидко) або `cargo install espflash --locked` (свіжіше,
~5–10 хв збірки). Перевірка: `espflash --version` (у проєкті перевірено на 4.6–4.7).

Перевірка готовності середовища:

```bash
cargo --version                                    # 1.9x
rustc --version
rustup target list --installed | grep riscv32imac  # має бути riscv32imac-unknown-none-elf
espflash --version
python3 --version
```

### Якщо інструментів немає зовсім

- **мережа/дзеркала**: `sudo pacman -Sy` перед встановленням;
- **rustup не ставиться**: пакет `rust` + `rust-src` з Arch теж працює, але тоді target треба
  доставляти `rustup`-ом — тому rustup краще;
- **`espflash` падає на `libudev`**: `sudo pacman -S systemd-libs` (udev потрібен для пошуку портів),
  або завжди передавайте `--port /dev/ttyUSB0` явно.

---

## 2. Збірка, тести, прошивка

Хост-тести рушіїв окремо (так само робить CI): `bash tools/test-host.sh`.
Узгодженість документації/реєстрації ігор/версій: `python3 tools/check-docs.py` (теж у CI).

```bash
cd nm-cyd-c5-arcade

bash tools/build-all.sh                # 1) хост-тести рушіїв → 2) cargo build --release --workspace
                                       # 3) dist/sd/GAMES/*.BIN → 4) dist/sdseed.bin   (~1–3 хв)
bash tools/flash-all.sh /dev/ttyUSB0            # build-all + лаунчер у factory + пакет ігор у sdseed
bash tools/flash-all.sh /dev/ttyUSB0 --no-seed  # тільки лаунчер, /GAMES на картці не оновлюється
cargo build --release -p cyd-game-chess    # одна гра (можна кілька ігор разом)
```

**Правила збірки (перевірено на помилках — не порушувати):**

- **лаунчер і гри — ЗАВЖДИ окремими cargo-інвокаціями.** `cargo build -p cyd-launcher -p cyd-game-heroes`
  падає з `error: no global memory allocator found but one is required`: уніфікація фіч у межах
  однієї інвокації тягне в гру фічі лаунчера (`psram-fb`, `esp-alloc`/Wi-Fi). Саме тому в
  `tools/build-all.sh` спершу `cargo build --release -p cyd-launcher`, а потім
  `cargo build --release --workspace --exclude cyd-launcher --exclude cyd-c5-wifi`;
  `cyd-c5-wifi` теж окремо (він дає глобальний алокатор).
- **кілька ігор разом збирати можна** (`-p cyd-game-a -p cyd-game-b`) — вони без фіч, що конфліктують;
- одна гра для швидкої ітерації: `cargo build --release -p cyd-game-heroes` (~3 с після кешу);
- після правок у `cyd-c5-common` перевіряти `--workspace --exclude cyd-launcher --exclude cyd-c5-wifi`
  (інваріант 3), а не один крейт;
- `espflash` потрібен лише для `save-image`/прошивки; компіляція й `bash tools/test-host.sh`
  працюють без нього (`build-all.sh` на кроці 3 впаде, якщо `espflash` не встановлено).

Що робить `flash-all.sh` (те саме руками, якщо скрипт недоступний):

```bash
espflash flash --non-interactive --chip esp32c5 --port /dev/ttyUSB0 --flash-size 16mb \
  --partition-table partitions.csv --target-app-partition factory \
  --erase-parts otadata target/riscv32imac-unknown-none-elf/release/cyd-launcher
espflash write-bin --chip esp32c5 --port /dev/ttyUSB0 0x810000 dist/sdseed.bin
```

- **Перед прошивкою** перевірити, що порт вільний: `fuser -v /dev/ttyUSB0` (інакше
  `Unable to acquire exclusive lock`).
- **Одна гра без лаунчера** (швидка ітерація): прошити крейт гри в `factory` — плата стартує одразу з
  неї; повернути лаунчер = `bash tools/flash-all.sh`.
- інсталяція ігор **інкрементальна**: `boot::install_sdpack_to_sd()` спершу звіряє розмір+CRC32
  файлу на картці й пише лише те, що відрізняється (`sd.game_matches`), а заміна наявного файлу йде
  через `<NAME>.TMP` + перевірку CRC перед підміною;
- `otadata` вміє скидати лише `--erase-parts otadata`; `espflash` не вміє активувати OTA-слот — це
  робить лаунчер (`crates/cyd-c5-common/src/boot.rs`).

---

## 3. Перевірка на залізі (без підключення дисплея до очей)

UART 115200 на `/dev/ttyUSB0`. Знімок екрана без перезавантаження:

```bash
python3 tools/screenshot.py /tmp/s.png /dev/ttyUSB0     # ~20–30 с: кадр друкується hex-дампом
```

Команди (детальніше — README §6 і скіл `nm-cyd-hardware-run`):

```bash
# лаунчер
printf 'PLAY CHESS.BIN\n' > /dev/ttyUSB0
printf 'DOWN\n' > /dev/ttyUSB0
printf 'FORMAT\n' > /dev/ttyUSB0     # переформатувати microSD у FAT32 (+ автоінсталяція ігор)

# Wi-Fi у лаунчері (див. docs/WIFI.md)
printf 'WSCAN\n' > /dev/ttyUSB0
printf 'WJOIN MyNet|<password>\n' > /dev/ttyUSB0   # розділювач — вертикальна риска
printf 'WSTATUS\n' > /dev/ttyUSB0                  # стан + мережі + heap
printf 'UCHECK\n'  > /dev/ttyUSB0                  # перевірити релізи на GitHub
printf 'UURL owner/repo asset\n' > /dev/ttyUSB0    # діагностика TLS+завантаження

# усередині гри
printf 'X' > /dev/ttyUSB0        # EXIT → лаунчер
printf 'D' > /dev/ttyUSB0        # DEMO on/off
printf '?' > /dev/ttyUSB0        # знімок екрана
```

Ознаки здорової прошивки: у UART іде лог `... selftest N/N failed=0` і `старт, кадр = XX ms`.
Тиша + `alive N` на `ttyACM0` = `esp-println` зібраний з `auto` (має бути `uart`).

---

## 4. Інваріанти (ламати — лише свідомо)

1. **`games/*/src/game.rs` — чиста логіка**: без `std`, `alloc`, `esp-hal`. Саме тому
   `tools/build-all.sh` компілює кожен рушій на хості (`rustc --test`) і ганяє юніт-тести. Додав
   `esp_hal::` у `game.rs` — зламав усі хост-тести.
2. **Залізо й малювання — тільки в `src/bin/main.rs`.** Спільні примітиви — `cyd-c5-common::ui`.
3. **Зміна API `cyd-c5-common` перезбирає лаунчер і всі 16 ігор** (спільний `target/`) — перевіряти
   `cargo build --release --workspace`, а не один крейт.
4. **`esp-println` — тільки `uart`** (`default-features = false, features = ["esp32c5","uart","critical-section"]`).
   З `auto` прошивка вішається на першому `println!` (на платі два USB-порти).
5. **Шрифти 1 bpp, `radius 0`** — 4 bpp + заокруглення дають AA-«пил» на панелі.
6. **2 MB на app-слот** (`factory`, `ota_0`, `ota_1`, `ota_2`): стежити за розміром `*.BIN`
   (`espflash save-image` друкує його).
7. **`partitions.csv`: кастомний data-розділ — лише іменований subtype** (`spiffs`), не `0x99`:
   `espflash` панікує на числовому hex.
8. **Калібрування тача прив'язане до `MADCTL 0xA0`**: змінив орієнтацію дисплея — калібруй тач заново.
9. **Перед стартом SPI2 усі три CS (`IO23`, `IO1`, `IO10`) — у `HIGH`**, при читанні з SD
   тримається `MOSI=0xFF`.
10. **SPI дисплея — 40 MHz.** Вище — поодинокі чужі пікселі на однотонних ділянках.
11. **3D-ігри — без `f32` у гарячих циклах**: у RV32IMAC немає FPU, тому тільки Q16.16 і таблиці
    синусів (`cybermaze`, `sokoban3d`).
12. **Wi-Fi живе лише в лаунчері** (`crates/cyd-c5-wifi`): `esp-radio` не можна додавати в
    `cyd-c5-common` — інакше всі 16 ігор виростуть на ~500 KB і отримають 100 KB купи.
13. **`esp_rtos::start()` — рівно один раз, у лаунчері, після `Board::init()` і до
    `WifiController::new()`.** Ігри планувальник не стартують. `WifiController` має єдиного
    власника — таск `worker`; UI звертається тільки через `net::request_scan/connect/disconnect`.
14. **Купа Wi-Fi (64 KB reclaimed + 36 KB DRAM) ініціалізується до `Board::init()`**, а головний
    цикл лаунчера мусить віддавати квант (`Timer::after(14ms).await`) — інакше таск Wi-Fi не
    виконується і скан/підключення зависають.
15. **`esp-radio` на C5: `BandMode::Auto` + країна `UA`** дають 2.4 + 5 ГГц; вибір мережі зі списку
    фіксує канал (`StationConfig::with_channel`), тому та сама SSID видна окремо як `2G` і `5G`.
16. **Облікові дані Wi-Fi живуть у `nvs` (до 32 мереж, сектори A/B, CRC32)**, а не на SD:
    `crates/cyd-c5-wifi/src/store.rs`. Пароль пишеться **лише після успішного підключення + DHCP**
    (не на спробу), читається для `*`, `FORGET` і передзаповнення поля клавіатури (підключення —
    лише після `OK`). Старий `SD:/WIFI.CFG` мігрується одноразово й видаляється; чужі дані ESP-IDF
    NVS у решті секторів стираються. **Автопідключення є** (перемикач `AUTO ON/OFF` у шапці,
    `WAUTO [ON|OFF]`, типово ON, зберігається в NVS): скан → найсильніша збережена мережа → connect;
    `DISC` ставить паузу до ручного підключення/перемикача.
17. **Кожен мережевий крок має таймаут** (DNS 10 с, TCP 20 с, TLS 25 с, SNTP 5 с, HTTP-загол./тіло
    15/30 с) і будь-яка UPDATE-дія обгорнута в `with_timeout(240 с)` у лаунчері: інакше
    `dns_query` без відповіді **зависає весь головний цикл** (перевірено на релізі — екран
    «замерзав», кнопки не реагували).
18. **Бюджет app-слота — 2 MB** (`partitions.csv`): лаунчер з TLS/оновленнями — ~1.1 MB.
    Після нових залежностей перевіряти `espflash save-image`; RAM: `.bss` ~130 KB,
    вільний `.stack` ~133 KB (фреймбуфер лаунчера — у PSRAM, див. 19).
19. **Лаунчер збирається з фічею `psram-fb`** (`cyd-c5-common`): його фреймбуфер 150 KB живе в
    PSRAM, а внутрішня SRAM іде під купу/стек для TLS. Тому `tools/build-all.sh` збирає лаунчер
    окремо, а ігри — `--workspace --exclude cyd-launcher --exclude cyd-c5-wifi` (інакше уніфікація
    фіч потягла б PSRAM і в ігри). `Board::init()` сам вибирає режим за фічею.
20. **Оновлення по Wi-Fi** (`crates/cyd-c5-wifi/src/{http,update,ca}.rs`): маніфест
    `releases/latest/download/MANIFEST.TXT` (версія + CRC32 кожного файла), завантаження в
    staging-розділ `dl`, перевірка (CRC32 + ESP-заголовок + `project_name`), потім гра →
    `SD:/GAMES`, лаунчер → **інший** OTA-слот (`ota_1`/`ota_2`) + `otadata` + reset.
    `factory` по Wi-Fi не перезаписується ніколи; `EXIT` з гри повертає в слот, записаний у штампі.
21. **TLS-корені піновані** в `ca.rs` (USERTrust ECC для github.com, ISRG Root X1 для CDN).
    Якщо GitHub змінить CA — рукостискання впаде з `TLS FAILED (CERT?)`, треба перегенерувати
    `ca.rs` з `/etc/ssl/certs/*.pem` (`openssl x509 -outform DER`). SNTP необов'язковий:
    без нього перевіряються ланцюжок/хост, але не строки дії сертифікатів.
22. **Документація не відстає від коду:** додав/змінив гру, команду збірки, інваріант, розкладку
    чи кількість ігор — у тому ж коміті оновив `AGENTS.md` і `README.md` (див. «Правило
    актуальності» на початку). Перевірка перед комітом: `python3 tools/check-docs.py` — валить
    розбіжність лічильників, зсувів, реєстрації ігор, версій. Зовнішні місця поза git (GitHub
    About-опис, Latest release) звіряти вручну — див. скіли `nm-cyd-docs-sync` і `nm-cyd-release`.
23. **Wi-Fi-сховище шифрується AES-CTR ключем із `HMAC(eFuse BLOCK_KEY0 [HMAC_UP], DOMAIN)`**, якщо
    ключ спалено; без ключа — plaintext-режим (у лог `шифрування немає`). Ключ у `BLOCK_KEY0`
    спалюється `espefuse.py burn_key BLOCK_KEY0 <32 B> HMAC_UP` (незворотно, read-protected); втрата
    ключа = перевведення всіх мереж. Не стирати й не використовувати цей блок під інші задачі;
    `nvs` (0x9000..0xE000) належить `store.rs` — не писати туди інші дані.

---

## 5. Розкладка

```text
crates/cyd-c5-common/src/   board (Board::init), spi (SharedSpiBus/Device), fb (320×240 Rgb565),
                            touch (XPT2046+калібрування), ui (палітра, 1bpp шрифти, кнопки, спільна Drawer-шухляда),
                            sd (MBR/GPT/Superfloppy, /GAMES, /SAVES, format_fat32 для відновлення картки), boot (OTA, sdseed, exit)
launcher/src/bin/main.rs    GameLauncher: меню, рекорди, PLAY/DEMO, прокрутка списку, INSTALL SD,
                            чип WI-FI у шапці, екран Wi-Fi і UART-команди WIFI/WSCAN/WJOIN/…
games/<name>/src/game.rs    правила гри — no_std, без залежностей (+ #[test] усередині)
games/<name>/src/bin/main.rs малювання/ввід на esp-hal, кнопки EXIT/DEMO (у меню/шухляді), UART
games/sokoban3d/src/game.rs 50 рівнів XSokoban у константі LEVELS (формат XSB)
games/jewels/src/bin/main.rs 3D-камінці (попіксельний градієнт+тінь), 6 ефектів свапу й 8 знищення,
                            підсвітка вибору/валідних цілей; тап діє на DOWN (стрибок XPT2046 при відпусканні)
games/td/src/game.rs        tower defense: грядка 9×5, рослини/зомбі/хвилі, xorshift-RNG, автопілот
games/bastion/src/game.rs   класичний tower defense: ізо-карта 9×9, звивистий шлях 37 клітинок,
                            4 вежі × 3 рівні, 4 вороги, 15 хвиль, золото/життя, автопілот
games/heroes/src/game.rs    покрокові мікробаталії (HoMM III): поле 16×11, черговість за швидкістю,
                            рух→атака, відплата, стрільці/LOS, заклинання, 12 рівнів кампанії, ШІ 3 рівнів
games/heroes/src/sprites.rs 4bpp аніме-спрайти (юніти 26×34, портрети 44×44, тайли 32×32) —
                            ГЕНЕРУЮТЬСЯ `tools/gen_heroes_sprites.py`, руками не правити
games/heroes/src/bin/main.rs поле з камерою, HUD-ініціатива, нижня панель, шухляда-меню (як billiard)
partitions.csv              16 MB, слоти по 2 MB: nvs 0x9000 · otadata 0xE000 ·
                            factory 0x10000 (лаунчер «золотий») · ota_0 0x210000 (гра) ·
                            ota_1 0x410000 / ota_2 0x610000 (A/B лаунчера) ·
                            sdseed 0x810000 · dl 0xA10000 (staging завантажень)
crates/cyd-c5-wifi/src/     Wi-Fi-стек лаунчера: net (esp-radio + esp-rtos + embassy-net + DHCP,
                            стан під critical_section), ui (екран мереж + екранна клавіатура),
                            store (NVS A/B, до 32 мереж, AUTO, AES-CTR/HMAC через eFuse),
                            http (TLS 1.3 + HTTP), update (маніфест/оновлення), ca (піновані корені TLS)
dist/                       генерується build-all.sh (у .gitignore)
tools/                      build-all.sh, flash-all.sh, test-host.sh, pack-sd.py, make-manifest.py,
                            check-docs.py (перевірка документації/реєстрації ігор/версій, у CI),
                            screenshot.py (знімок екрана), make-gif.py (GIF зі stdlib),
                            gen_heroes_sprites.py (генератор спрайтів HEROES → games/heroes/src/sprites.rs;
                            `--preview out.png` малює прев'ю-лист)
.agents/skills/             проєктні скіли для агентів (див. §0)
docs/                       HARDWARE.md, WIFI.md, PLAN-<GAME>.md, board.png, demo.gif
```

---

## 6. Додати нову гру

Повний покроковий чек-ліст — скіл **`nm-cyd-add-game`** (`.agents/skills/nm-cyd-add-game/SKILL.md`).
Коротко, що легко забути: `tools/test-host.sh` теж треба доповнити парою `"<name>:games/<name>/src/game.rs"`
(поряд із `build-all.sh` і `pack-sd.py`), упаковані рекорди потребують розпакування в `display_best()`,
а `README.md` §4, лічильники «N ігор», `AGENTS.md` §5, `docs/PLAN-<NAME>.md` і `CHANGELOG.md`
оновлюються в тому самому коміті.

---

## 7. Чого не робити

- не комітити `target/` і `dist/` (вони в `.gitignore`; після `build-all.sh` `git status --short`
  має лишатися порожнім);
- не правити `dist/*.bin` руками — вони генеруються;
- не міняти `partitions.csv` без синхронної правки констант у `crates/cyd-c5-common/src/boot.rs`
  (`OTA0/OTA1/OTA2/SDSEED/DL`) і `tools/flash-all.sh` (`0x810000`), а також таблиці в
  `docs/HARDWARE.md`;
- не збирати лаунчер і гру однією cargo-інвокацією (уніфікація фіч → `no global memory
  allocator found`); лаунчер — `-p cyd-launcher`, ігри — `--workspace --exclude cyd-launcher
  --exclude cyd-c5-wifi`, див. §2;
- не правити `games/heroes/src/sprites.rs` руками — він генерується `tools/gen_heroes_sprites.py`;
- не лишати `AGENTS.md`/`README.md` застарілими: число ігор, таблиця ігор, розкладка, команди
  збірки й інваріанти оновлюються в тому ж коміті, що й зміна коду (інваріант 22);
- не додавати `std`/`alloc`/`Vec` у код, що йде у 2 MB слот;
- не прошивати навмання: плата одна, на ній тримається робочий стенд (перед `flash-all.sh` —
  `fuser -v /dev/ttyUSB0`);
- не змішувати мови в документації: тільки українська та англійська;
- не додавати `esp-radio`/`embassy-net` у `cyd-c5-common` чи в ігри — тільки `cyd-c5-wifi`;
- не викликати `esp_rtos::start()` в іграх і не «просувати» `WifiController` в UI-код
  (лише `net::request_*`), див. інваріанти 12–21, [`docs/WIFI.md`](docs/WIFI.md) і скіл `nm-cyd-wifi-ota`;
- не перезаписувати `factory` по Wi-Fi — оновлення йдуть лише в `ota_1`/`ota_2`.

---

## 8. Навігація по коду (економія токенів)

~48 тисяч рядків Rust не читати цілком. Порядок:

1. `lsp_symbols <file>` — структура файлу;
2. `lsp_definition` / `lsp_references` — де символ і хто його викликає;
3. `read` з `offset`/`limit` навколо потрібного рядка;
4. `code-index find NAME` — пошук символу по всьому дереву;
5. `ast-grep run -p 'PATTERN' -l rust games/` — структурний пошук.

`rust-analyzer` для цього воркспейсу стартує з кореня (`Cargo.toml`), `clangd` тут не потрібен.
