---
name: nm-cyd-release
description: Готує й публікує реліз nm-cyd-c5-arcade — бамп версії, CHANGELOG, тег vX.Y.Z, GitHub Release з ассетами, оновлення About. Use when робиш реліз, піднімаєш версію або оновлюєш GitHub About/теги.
---

# Реліз nm-cyd-c5-arcade (vX.Y.Z)

Реліз потрібен для оновлень лаунчера по Wi-Fi: `.github/workflows/release.yml` на тег `v*` збирає
`cyd-launcher.bin`, `MANIFEST.TXT` (версія з `Cargo.toml`) і `dist/sd/GAMES/*.BIN` та публікує їх як
ассети GitHub Release. Лаунчер тягне `releases/latest/download/...` — без нового релізу оновлення не
бачать нових ігор.

## Кроки

1. **Версія.** Semver: нова гра/фіча → minor (`0.6.0`), виправлення → patch. Оновити
   `[workspace.package] version` у `Cargo.toml` і ті самі версії в `Cargo.lock` (пакети `cyd-*`;
   `cargo build` оновлює сам, або виправити всі `[[package]] name = "cyd-…"`).
2. **CHANGELOG.** Перейменувати `## [Unreleased] — <дата>` на `## [X.Y.Z] — YYYY-MM-DD`, за потреби
   одразу додати новий порожній `## [Unreleased]`.
3. **Документація.** Оновити `README.md`/`AGENTS.md`/`docs/*` (див. скіл `nm-cyd-docs-sync`), якщо
   змінилися кількість ігор, команди, розкладка чи поведінка.
4. **Автоперевірка.** `python3 tools/check-docs.py` (мусить бути OK), `bash tools/test-host.sh`.
5. **GitHub About (поза git!).** Якщо змінилися кількість ігор або можливості, оновити опис:
   ```bash
   gh repo edit nudykw/nm-cyd-c5-arcade \
     --description "GameLauncher + 16 ігор на Rust для NM-CYD-C5 (ESP32-C5): bare-metal esp-hal, microSD, Wi-Fi 2.4/5 ГГц + OTA, ST7789 + XPT2046"
   gh repo view nudykw/nm-cyd-c5-arcade --json description
   ```
6. **Коміт і тег.**
   ```bash
   git add -A && git commit -m "release: vX.Y.Z — <короткий опис>"
   git tag -a vX.Y.Z -m "vX.Y.Z"
   git push && git push origin vX.Y.Z
   ```
7. **Дочекатися workflow** і перевірити результат:
   ```bash
   gh run watch "$(gh run list --workflow Release --limit 1 --json databaseId --jq '.[0].databaseId')" --exit-status
   gh release view vX.Y.Z --json assets --jq '[.assets[].name]'
   gh repo view nudykw/nm-cyd-c5-arcade --json latestRelease --jq '.latestRelease.tagName'
   ```
   Ассетів має бути `лаунчер + MANIFEST.TXT + усі ігри` (зараз 18). У `MANIFEST.TXT` —
   `version=X.Y.Z`.

## Критерій завершення

- `python3 tools/check-docs.py` → OK (ігор/версія збігаються);
- коміт і тег `vX.Y.Z` запушені, Release workflow — success;
- `gh release view vX.Y.Z` містить `cyd-launcher.bin`, `MANIFEST.TXT` і всі `*.BIN`;
- Latest release на GitHub = `vX.Y.Z`, About-опис актуальний.
