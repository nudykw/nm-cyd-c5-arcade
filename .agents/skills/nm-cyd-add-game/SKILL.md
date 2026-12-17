---
name: nm-cyd-add-game
description: Додає нову гру до nm-cyd-c5-arcade — крейт, workspace, build-all/pack-sd/test-host, KNOWN_GAMES, іконка, рекорди, документація. Use when додаєш нову гру або змінюєш список ігор.
---

# Додати нову гру (ESP32-C5 arcade)

Еталонна структура — `games/ttt/` (мінімальна) або `games/heroes/` (кампанія, спрайти, шухляда-меню).
Усі правила гри — `src/game.rs` (чистий `no_std`, без `alloc`, `esp-hal`, `f32` у гарячих циклах);
малювання, тач, UART — тільки `src/bin/main.rs`.

## Кроки

1. **Крейт.** `games/<name>/` за зразком сусідньої гри: `Cargo.toml` (`name = "cyd-game-<name>"`,
   `[[bin]]`), `build.rs` (`-Tlinkall.x`), `src/lib.rs` (`#![no_std] pub mod game;`),
   `src/game.rs` (логіка + `#[test]` усередині), `src/bin/main.rs` (залізо, `EXIT`, `DEMO`,
   UART `X`/`Q`/`D`/`?`).
2. **Workspace.** Додати крейт у `[workspace] members` кореневого `Cargo.toml`.
3. **Три скрипти (не забути жоден):**
   - `tools/build-all.sh`: пара `"cyd-game-<name>:<NAME>.BIN"` у експорті `.BIN`;
   - `tools/pack-sd.py`: ім'я файлу в списку `order`;
   - `tools/test-host.sh`: пара `"<name>:games/<name>/src/game.rs"` (CI ганяє саме його).
4. **Лаунчер.** Запис у `KNOWN_GAMES` (`launcher/src/bin/main.rs`): `bin_name`, `save_name`,
   `title`, `genre`, `supports_demo`, `badge` (`GameBadge::New`/`Updated`/`None` — мітки
   `NEW`/`UPD` у списку), `icon_id` + піксель-арт 28×28 у `draw_game_icon`. Список ігор
   сортується за алфавітом (`entry_less`), окремого поля `order` немає.
5. **Рекорди.** `board.save_best("<NAME>", …)` / `board.load_best("<NAME>")` →
   `SD:/SAVES/<NAME>.SAV`. Якщо слово упаковане (прогрес + налаштування, як `BILLIARD.SAV` /
   `HEROES.SAV`) — додати розпакування в `display_best()` лаунчера, інакше в `BEST` буде сире число.
6. **Шухляда-меню** (якщо потрібне приховане меню) — спільна `cyd_c5_common::ui::Drawer`:
   видимий язичок 10×56 на правому краю (`x 310..320`), зона чутливості 15×56 (`HANDLE_HIT_W`,
   `x 305..320`), панель 240 px. Відкривається лише тапом по язичку (свайпу немає), закривається
   тапом ліворуч від панелі; бій/симуляція під відкритою шухлядою заморожені.
7. **Генерована графіка** (як `tools/gen_heroes_sprites.py` → `games/heroes/src/sprites.rs`):
   скрипт детермінований, `sprites.rs` у git, перегенерація `python3 tools/gen_heroes_sprites.py`
   (`--preview /tmp/x.png` — прев'ю); руками згенерований файл не правити.
8. **Документи в тому ж коміті** (див. скіл `nm-cyd-docs-sync`): `docs/PLAN-<NAME>.md`, рядок у
   `README.md` §4, лічильники «N ігор» у `README.md`/`AGENTS.md`, `AGENTS.md` §5 (розкладка),
   запис у `CHANGELOG.md` (`## [Unreleased]` → `### Додано`).

## Перевірка

```bash
bash tools/build-all.sh                 # хост-тести + збірка + .BIN + sdseed
grep -n "ігор" AGENTS.md README.md      # числа мусять збігатися з ls games | wc -l
```

Далі — `nm-cyd-hardware-run` (прошити й зняти екран). Розмір `.BIN` мусить бути < 2 MB (app-слот).

## Критерій завершення

- `bash tools/build-all.sh` проходить без помилок (усі хост-тести, включно з новою грою);
- гра є в `KNOWN_GAMES`, `build-all.sh`, `pack-sd.py`, `test-host.sh`, `Cargo.toml`;
- `docs/PLAN-<NAME>.md`, `README.md` §4, лічильники, `AGENTS.md` §5 і `CHANGELOG.md` оновлені;
- на платі гра запускається з лаунчера, `EXIT` повертає в лаунчер, рекорд показується в `BEST`.
