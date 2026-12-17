---
name: nm-cyd-hardware-run
description: Збирає, прошиває та перевіряє nm-cyd-c5-arcade на платі NM-CYD-C5 по /dev/ttyUSB0 — build-all, flash-all, screenshot, UART-команди, діагностика. Use when треба зібрати, прошити, зняти екран або перевірити прошивку на залізі.
---

# Збірка, прошивка й перевірка на платі

Плата одна, на ній робочий стенд. Порт — `/dev/ttyUSB0` (CH340, 115200); `/dev/ttyACM0` (native
USB) на цій платі **не працює**. Деталі заліза — `docs/HARDWARE.md`.

## Перед прошивкою

```bash
fuser -v /dev/ttyUSB0        # мусить бути вільно (інакше Unable to acquire exclusive lock)
```

## Збірка й прошивка

```bash
bash tools/build-all.sh                 # хост-тести → збірка → dist/sd/GAMES/*.BIN → dist/sdseed.bin
bash tools/flash-all.sh /dev/ttyUSB0            # build-all + лаунчер у factory + sdseed
bash tools/flash-all.sh /dev/ttyUSB0 --no-seed  # лише лаунчер, /GAMES на картці не чіпається
bash tools/flash-all.sh /dev/ttyUSB0 --no-seed --yes  # без інтерактивного питання
```

- **Лаунчер і гри — завжди окремими `cargo`-інвокаціями** (`build-all.sh` уже так робить):
  `cargo build --release -p cyd-launcher` і
  `cargo build --release --workspace --exclude cyd-launcher --exclude cyd-c5-wifi`.
  Разом → `no global memory allocator found` через уніфікацію фіч.
- Одна гра для швидкої ітерації: `cargo build --release -p cyd-game-<name>` (~3 с після кешу).
- **Одна гра без лаунчера:** прошити її в `factory` — плата стартує одразу з гри; повернути
  лаунчер = знову `bash tools/flash-all.sh --no-seed`.
- **sdseed і microSD:** у ROM-bootloader `espflash` не керує `CS` картки (IO10), і 1.7 MB трафіку
  можуть пошкодити FAT32. Найбезпечніше — вийняти картку на час заливки `sdseed`; `flash-all.sh`
  питає підтвердження (для скриптів — `--yes`). Картка не монтується → `FORMAT SD` (два тапи) або
  UART `FORMAT`; лаунчер сам поставить усі ігри з `sdseed`.

Ручна прошивка (те саме, що робить `flash-all.sh`):

```bash
espflash flash --non-interactive --chip esp32c5 --port /dev/ttyUSB0 --flash-size 16mb \
  --partition-table partitions.csv --target-app-partition factory \
  --erase-parts otadata target/riscv32imac-unknown-none-elf/release/cyd-launcher
espflash write-bin --chip esp32c5 --port /dev/ttyUSB0 0x810000 dist/sdseed.bin
```

`0x810000` — зсув `sdseed` (2 MB слоти; `otadata` вміє скидати лише `--erase-parts otadata`,
активацію OTA-слотів робить лаунчер). Розмір app-образу < 2 MB (`espflash save-image` друкує).

## Перевірка без очей на дисплеї

```bash
python3 tools/screenshot.py /tmp/s.png /dev/ttyUSB0   # ~20–30 с: кадр друкується hex-дампом
```

Ознаки здорової прошивки в UART: `... selftest N/N failed=0` і `старт, кадр = XX ms`.
Тиша + `alive N` на `ttyACM0` = `esp-println` зібраний з `auto` (мусить бути `uart`, інваріант 4).

UART-команди (повний список — `README.md` §6, Wi-Fi/OTA — `docs/WIFI.md`):

```bash
printf 'PLAY CHESS.BIN\n' > /dev/ttyUSB0
printf 'DOWN\n' > /dev/ttyUSB0
printf 'FORMAT\n' > /dev/ttyUSB0          # переформатувати microSD (FAT32) + автоінсталяція ігор
printf 'WSCAN\n' > /dev/ttyUSB0           # Wi-Fi: скан; WJOIN MyNet|pass, WSTATUS, UCHECK, UURL owner/repo asset
printf 'X' > /dev/ttyUSB0                 # у грі: EXIT → лаунчер
printf 'D' > /dev/ttyUSB0                 # у грі: DEMO on/off
printf '?' > /dev/ttyUSB0                 # у грі: знімок екрана (те саме робить screenshot.py)
```

## Типові збої

| симптом | причина / рішення |
|---|---|
| `Unable to acquire exclusive lock` | порт зайнятий (`tio`, інший `espflash`): `fuser -v /dev/ttyUSB0` |
| `Permission denied` на `/dev/ttyUSB0` | користувач не в групі `uucp`: `sudo usermod -aG uucp $USER` + релогін |
| тиша в UART, `alive` на `ttyACM0` | `esp-println` з `auto` замість `uart` (інваріант 4) |
| `no global memory allocator found` | лаунчер і гри зібрані однією `cargo`-інвокацією — збирати окремо |
| `LAUNCHER: SD недоступна: FsError` | FAT пошкоджено: `FORMAT SD` (два тапи) або UART `FORMAT` |
| білий екран / SD не монтується | не піднято один із CS до старту SPI2, або картка не FAT32 |

## Критерій завершення

- `fuser` вільний, `build-all.sh` пройшов, прошивка завершилась без помилок;
- у UART видно `selftest N/N failed=0` і кадр без зависання;
- для зміни UI/гри — знято скріншот `tools/screenshot.py` і перевірено вміст.
