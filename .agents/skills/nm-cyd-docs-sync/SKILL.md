---
name: nm-cyd-docs-sync
description: Синхронізує документацію nm-cyd-c5-arcade з кодом перед комітом — лічильники ігор, таблиця README, розкладка AGENTS, PLAN, CHANGELOG. Use when додаєш гру, міняєш команди, інваріанти, розкладку або кількість ігор.
---

# Синхронізація документації з кодом (інваріант 22)

`AGENTS.md` і `README.md` — живі документи; будь-яка зміна коду оновлює їх **у тому самому коміті**.
Застаріле число чи команда — це баг.

## Що перевірити

| зміна | де оновити |
|---|---|
| нова/видалена гра | `games/` ↦ лічильники «N ігор» у `README.md` (заголовок, опис, §8/§9/§10) і `AGENTS.md`; рядок у таблиці `README.md` §4; розкладка `AGENTS.md` §5; `docs/PLAN-<NAME>.md`; `CHANGELOG.md` |
| список ігор/крейтів | `Cargo.toml` members, `tools/build-all.sh`, `tools/pack-sd.py` (`order`), `tools/test-host.sh`, `KNOWN_GAMES` лаунчера |
| команди збірки/прошивки | `AGENTS.md` §2, `README.md` §3, скіли `.agents/skills/` |
| розкладка флеша / `partitions.csv` | `docs/HARDWARE.md` (таблиця зсувів!), `AGENTS.md` §5, `README.md` §5/§11, константи `boot.rs` і `tools/flash-all.sh`, `docs/WIFI.md` |
| інваріанти | `AGENTS.md` §4 і відповідний розділ `README.md`/`docs/` |
| UART-команди/поведінка UI | `README.md` §6/§11, `docs/WIFI.md`, `AGENTS.md` §3 |
| Wi-Fi/OTA | `docs/WIFI.md`, `README.md` §11, скіл `nm-cyd-wifi-ota` |
| версія/історія | `CHANGELOG.md` → `## [Unreleased]` (Додано/Змінено/Виправлено); реліз — скіл `nm-cyd-release` |
| GitHub About (поза git) | `gh repo edit nudykw/nm-cyd-c5-arcade --description "…"` — кількість ігор і фічі в описі репозиторію |

## Факти, які найчастіше відстають

- кількість ігор: джерело істини — `ls games | wc -l` (зараз **16**);
- розкладка флеша: джерело істини — `partitions.csv` (16 MB, слоти по 2 MB: `factory` 0x10000,
  `ota_0` 0x210000, `ota_1` 0x410000, `ota_2` 0x610000, `sdseed` 0x810000, `dl` 0xA10000);
- розмір app-слота — **2 MB**, не 1 MB;
- кількість рушіїв у CI = кількість ігор (зараз 16), не 11/13;
- фреймбуфер лаунчера — у **PSRAM** (фічею `psram-fb`), ігри — у внутрішній SRAM;
- купа Wi-Fi — 116 KB (64 reclaimed + 52 DRAM), лаунчер ~1.1 MB із 2 MB слота.

## Перевірка перед комітом

```bash
python3 tools/check-docs.py      # лічильники, зсуви, реєстрація ігор, версія vs Cargo.lock/CHANGELOG
git diff --stat
bash tools/test-host.sh
```

`tools/check-docs.py` запускається і в CI (`host-tests`), тому забутий лічильник або гру в
`build-all.sh`/`pack-sd.py`/`test-host.sh`/`KNOWN_GAMES`/`Cargo.toml` валить збірку. Опис
репозиторію на GitHub скрипт перевірити не може (він поза git) — його звіряй вручну через
`gh repo view --json description`.

## Критерій завершення

- `grep` не знаходить старих чисел/зсувів, лічильники збігаються з `ls games | wc -l`;
- `python3 tools/check-docs.py` → OK; `AGENTS.md` §5/§2 і `README.md` описують команди, які
  справді працюють;
- `CHANGELOG.md` має запис про зміну; GitHub About актуальний;
- зміни документації й коду — в одному коміті.
