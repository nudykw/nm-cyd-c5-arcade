#!/usr/bin/env python3
"""Детермінована перевірка узгодженості документації, списку ігор і версій (інваріант 22).

Ловить те, що вже траплялося в цьому репозиторії:
- застарілі числа «N ігор» у README/AGENTS/docs;
- старі зсуви флеша (0x310000 / 0x110000) у документації;
- таблицю флеша в docs/HARDWARE.md, що розійшлася з partitions.csv;
- гру, забуту в Cargo.toml / build-all.sh / pack-sd.py / test-host.sh / KNOWN_GAMES;
- версію в Cargo.toml, Cargo.lock і CHANGELOG, що розійшлися.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
errors: list[str] = []


def fail(msg: str) -> None:
    errors.append(msg)


def read(rel: str) -> str:
    return (ROOT / rel).read_text(encoding="utf-8")


def main() -> int:
    game_dirs = sorted(p.name for p in (ROOT / "games").iterdir() if p.is_dir())
    game_count = len(game_dirs)

    # 1. Лічильник «N ігор» у README/AGENTS/docs мусить дорівнювати кількості games/*.
    doc_files = [ROOT / "README.md", ROOT / "AGENTS.md", *sorted((ROOT / "docs").glob("*.md"))]
    for path in doc_files:
        for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for m in re.finditer(r"(?<![0-9A-Za-z])(\d+)\s+ігор", line):
                if int(m.group(1)) != game_count:
                    fail(f"{path.relative_to(ROOT)}:{lineno}: '{m.group(0)}', а ігор {game_count}")

    # 2. Старі зсуви флеша (до переходу на слоти 2 MB).
    stale_offsets = ("0x310000", "0x311000", "0x110000", "0x111000")
    for path in doc_files:
        text = path.read_text(encoding="utf-8")
        for bad in stale_offsets:
            if bad in text:
                fail(f"{path.relative_to(ROOT)}: застарілий зсув {bad}")

    # 3. Таблиця флеша в docs/HARDWARE.md мусить збігатися з partitions.csv.
    parts: dict[int, tuple[str, int]] = {}
    for line in read("partitions.csv").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        cols = [c.strip() for c in line.split(",")]
        name, offset, size = cols[0], int(cols[3], 16), int(cols[4], 16)
        parts[offset] = (name, size)

    def size_label(n: int) -> str:
        if n % (1024 * 1024) == 0:
            return f"{n // (1024 * 1024)} MB"
        return f"{n // 1024} KB"

    hw = read("docs/HARDWARE.md")
    hw_rows: dict[int, tuple[str, str]] = {}
    for m in re.finditer(r"^\|\s*`(0x[0-9A-Fa-f]+)`\s*\|\s*([^|]+?)\s*\|\s*`([^`]+)`\s*\|", hw, re.M):
        hw_rows[int(m.group(1), 16)] = (m.group(3), m.group(2).strip())
    for offset, (name, size) in parts.items():
        if offset not in hw_rows:
            fail(f"docs/HARDWARE.md: немає рядка для розділу {name} (0x{offset:08X})")
            continue
        hw_name, hw_size = hw_rows[offset]
        if hw_name != name:
            fail(f"docs/HARDWARE.md: за зсувом 0x{offset:08X} — '{hw_name}', а в partitions.csv '{name}'")
        if hw_size != size_label(size):
            fail(f"docs/HARDWARE.md: розмір {name} — '{hw_size}', а в partitions.csv '{size_label(size)}'")
    for offset in hw_rows:
        if offset not in parts:
            fail(f"docs/HARDWARE.md: зайвий рядок зсуву 0x{offset:08X} (немає в partitions.csv)")

    # 4. Кожна гра зареєстрована в усіх п'яти місцях.
    members = set(re.findall(r'"games/([a-z0-9_]+)"', read("Cargo.toml")))
    build_all = read("tools/build-all.sh")
    build_crates = set(re.findall(r'"cyd-game-([a-z0-9_]+):[A-Z0-9_]+\.BIN"', build_all))
    bin_names = set(re.findall(r'"cyd-game-[a-z0-9_]+:([A-Z0-9_]+\.BIN)"', build_all))
    host_pairs = set(re.findall(r'"[a-z0-9_]+:games/([a-z0-9_]+)/src/game\.rs"', read("tools/test-host.sh")))
    order_block = re.search(r"order\s*=\s*\[(.*?)\]", read("tools/pack-sd.py"), re.S)
    pack_order = set(re.findall(r'"([A-Z0-9_]+\.BIN)"', order_block.group(1) if order_block else ""))
    known_games = set(re.findall(r'bin_name:\s*"([A-Z0-9_]+\.BIN)"', read("launcher/src/bin/main.rs")))
    expected_dirs = set(game_dirs)

    for label, got in (
        ("Cargo.toml members", members),
        ("tools/build-all.sh", build_crates),
        ("tools/test-host.sh", host_pairs),
    ):
        if got != expected_dirs:
            fail(f"{label}: не збігається з games/*: бракує {sorted(expected_dirs - got)}, зайві {sorted(got - expected_dirs)}")
    if pack_order != bin_names:
        fail(f"tools/pack-sd.py order: не збігається з build-all.sh: бракує {sorted(bin_names - pack_order)}, зайві {sorted(pack_order - bin_names)}")
    if known_games != bin_names:
        fail(f"KNOWN_GAMES: не збігається з build-all.sh: бракує {sorted(bin_names - known_games)}, зайві {sorted(known_games - bin_names)}")

    # 5. Версія: Cargo.toml = пакети cyd-* у Cargo.lock = перший номерний розділ CHANGELOG.
    m = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', read("Cargo.toml"), re.M | re.S)
    version = m.group(1) if m else None
    if not version:
        fail("Cargo.toml: не знайдено [workspace.package] version")
    else:
        lock = read("Cargo.lock")
        for name, lock_ver in re.findall(r'\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"', lock):
            if name.startswith("cyd-") and lock_ver != version:
                fail(f"Cargo.lock: {name} {lock_ver}, а Cargo.toml {version}")
        cl = read("CHANGELOG.md")
        first = re.search(r"^## \[(\d+\.\d+\.\d+)\]", cl, re.M)
        if not first:
            fail("CHANGELOG.md: немає жодного розділу [X.Y.Z]")
        elif first.group(1) != version:
            fail(f"CHANGELOG.md: остання версія {first.group(1)}, а Cargo.toml {version}")

    if errors:
        print("check-docs: ПОМИЛКИ:")
        for e in errors:
            print(f"  - {e}")
        return 1
    print(f"check-docs: OK (ігор {game_count}, версія {version})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
