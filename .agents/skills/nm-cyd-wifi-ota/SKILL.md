---
name: nm-cyd-wifi-ota
description: Працює з Wi-Fi стеком і OTA-оновленнями лаунчера nm-cyd-c5-arcade — інваріанти 12–21, таймаути, купа, піновані TLS-корені, A/B слоти, діагностика UART. Use when змінюєш cyd-c5-wifi, Wi-Fi екран, оновлення з GitHub Releases або ловиш зависання.
---

# Wi-Fi і OTA лаунчера

Джерело деталей — `docs/WIFI.md`; інваріанти 12–21 у `AGENTS.md`. Стек живе **тільки** в
`crates/cyd-c5-wifi` (залежить від `cyd-c5-common`, не навпаки); ігри його не тягнуть.

## Що де

| файл | роль |
|---|---|
| `src/net.rs` | `esp-radio` + `esp-rtos` + `embassy-net` + DHCP; єдиний власник `WifiController` — таск `worker`; UI тільки через `net::request_scan/connect/disconnect` |
| `src/ui.rs` | екран мереж і екранна клавіатура (примітиви — `cyd-c5-common::ui`) |
| `src/http.rs` | TLS 1.3 + HTTP з таймаутами |
| `src/update.rs` | маніфест `MANIFEST.TXT`, staging `dl`, перевірка CRC/заголовка/`project_name`; `DEFAULT_REPO = "nudykw/nm-cyd-c5-arcade"` |
| `src/ca.rs` | піновані TLS-корені (USERTrust ECC для github.com, ISRG Root X1 для CDN) |

## Жорсткі правила

- `esp_radio`/`embassy-net` **не можна** додавати в `cyd-c5-common` чи ігри (інакше +~500 KB і
  100 KB купи кожній грі).
- `esp_rtos::start()` — рівно один раз, у лаунчері, після `Board::init()` і **до** `WifiController::new()`.
- Головний цикл лаунчера віддає квант `Timer::after(14ms).await` — без нього worker не виконується
  і скан/підключення зависають.
- Купа Wi-Fi (64 KB reclaimed + 52 KB DRAM = 116 KB) ініціалізується **до** `Board::init()`.
- Лаунчер збирається з фічею `psram-fb` (фреймбуфер у PSRAM, внутрішня SRAM під TLS-стек).
- Кожен мережевий крок має таймаут (DNS 10 с, TCP 20 с, TLS 25 с, SNTP 5 с, HTTP-заголовки/тіло
  15/30 с), будь-яка UPDATE-дія — `with_timeout(240 с)`: `dns_query` без таймауту вішав головний цикл.
- `BandMode::Auto` + країна `UA` → 2.4 + 5 ГГц; вибір у списку фіксує канал
  (`StationConfig::with_channel`), тому та сама SSID видна окремо як `2G` і `5G`.
- Облікові дані зберігаються в `nvs` (`crates/cyd-c5-wifi/src/store.rs`): до 32 мереж, сектори A/B,
  CRC32; запис **лише після** `StationConnected` + DHCP. Старий `SD:/WIFI.CFG` мігрується й видаляється.
  Якщо в eFuse `BLOCK_KEY0` спалено ключ `HMAC_UP` — payload шифрується AES-CTR (ключ із HMAC),
  інакше plaintext NVS. Автопідключення керується перемикачем `AUTO ON/OFF` / `WAUTO [ON|OFF]`.
- `factory` по Wi-Fi не перезаписується **ніколи**: лаунчер пише в інший слот `ota_1`/`ota_2` +
  `otadata` + reset; `EXIT` з гри повертає в слот зі штампа (`ota_0`). Ігри → `SD:/GAMES/<NAME>.BIN`.
- Файл качається в staging `dl` (2 MB) і перевіряється (розмір + CRC32 + ESP-заголовок 0xE9 +
  `project_name`) **до** запису в слот/SD.
- Якщо GitHub змінить CA → `TLS FAILED (CERT?)`: перегенерувати `ca.rs` з `/etc/ssl/certs/*.pem`
  (`openssl x509 -outform DER`). SNTP необов'язковий (без нього перевіряється ланцюжок/хост, не дати).

## Діагностика

```bash
printf 'WSCAN\n' > /dev/ttyUSB0
printf 'WJOIN MyNet|<pass>\n' > /dev/ttyUSB0   # | — розділювач, регістр зберігається
printf 'WAUTO ON\n' > /dev/ttyUSB0             # перемикач автопідключення (зберігається в NVS)
printf 'WSTATUS\n' > /dev/ttyUSB0              # фаза, SSID, IP, heap, saved/auto/crypto, мережі
printf 'WKB 0\n' > /dev/ttyUSB0                # клавіатура для мережі №0 (без тачу)
printf 'WTAP 100 70\n' > /dev/ttyUSB0          # тап по координатах (без пальця)
printf 'UCHECK\n' > /dev/ttyUSB0               # перевірка релізів
printf 'USTATUS\n' > /dev/ttyUSB0              # стан оновлення + файли + вільна купа
printf 'UURL nudykw/nm-cyd-c5-arcade MANIFEST.TXT\n' > /dev/ttyUSB0   # діагностика TLS/редіректу
python3 tools/screenshot.py /tmp/w.png /dev/ttyUSB0
```

Типові причини: `WIFI ERR` → радіо не піднялось (RAM або `esp_rtos::start` не до `WifiController::new`);
`AUTH/WRONG PASSWORD` → WPA3-only AP; `CONNECTED, NO IP` → DHCP; зависання UI → зник
`Timer::after(...).await`; `IMAGE CHECK FAILED` → розмір/CRC/заголовок; `MANIFEST INVALID` → формат
`version=` / `launcher …` / `game …`; `404` → немає релізу з `MANIFEST.TXT`.

## Перевірка

```bash
bash tools/build-all.sh                  # лаунчер окремо; образ < 2 MB, звірити розмір save-image
cargo build --release --workspace --exclude cyd-launcher --exclude cyd-c5-wifi  # ігри не постраждали
```

## Критерій завершення

- збірка проходить окремими інвокаціями; лаунчер збирається з `psram-fb`, розмір < 2 MB;
- `cyd-c5-wifi` не з'явився в залежностях `cyd-c5-common` чи ігор;
- на платі Wi-Fi команди/екран працюють (UART-діагностика вище), а OTA не пише у `factory`;
- `docs/WIFI.md` і `README.md` §11 оновлені, якщо змінилися команди/поведінка.
