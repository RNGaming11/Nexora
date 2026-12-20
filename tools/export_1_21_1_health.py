#!/usr/bin/env python3
"""Export the exact 1.21.1 damage catalog, tags and player synchronized-float IDs."""

import json
from pathlib import Path
import zipfile

try:
    from . import export_1_21_1_gameplay_facts
except ImportError:
    import export_1_21_1_gameplay_facts


EXPORTER = "dev.horizonlab.parity.Vanilla1211HealthExporter"
SOURCE = (
    Path(__file__).resolve().parents[1]
    / "tools/java/dev/horizonlab/parity/Vanilla1211HealthExporter.java"
)
def export_damage_tags(server_game_jar: Path, output: Path) -> int:
    tags = {}
    with zipfile.ZipFile(server_game_jar) as archive:
        for info in archive.infolist():
            name = info.filename
            marker = "/tags/damage_type/"
            if info.is_dir() or not name.startswith("data/") or marker not in name or not name.endswith(".json"):
                continue
            namespace, relative = name[len("data/"):].split(marker, 1)
            relative = relative[:-5]
            if (
                not namespace
                or "/" in namespace
                or not relative
                or any(part in ("", ".", "..") for part in relative.split("/"))
            ):
                raise ValueError(f"Unsafe 1.21.1 damage tag path: {name}")
            key = namespace + ":" + relative
            if key in tags:
                raise ValueError(f"Duplicate 1.21.1 damage tag: {key}")
            raw = archive.read(info).decode("utf-8")
            parsed = json.loads(raw)
            if not isinstance(parsed, dict) or not isinstance(parsed.get("values"), list):
                raise ValueError(f"Malformed 1.21.1 damage tag: {name}")
            tags[key] = raw
    if not tags:
        raise ValueError("The official 1.21.1 server jar contains no damage-type tags")
    output.mkdir(parents=True, exist_ok=True)
    (output / "damage-tags.json").write_text(
        json.dumps(dict(sorted(tags.items())), separators=(",", ":")),
        encoding="utf-8",
    )
    return len(tags)


def validate(output: Path) -> dict:
    ids = json.loads((output / "player-float-ids.json").read_text(encoding="utf-8"))
    catalog = json.loads((output / "damage-catalog.json").read_text(encoding="utf-8"))
    tags = json.loads((output / "damage-tags.json").read_text(encoding="utf-8"))

    if not isinstance(ids, dict):
        raise ValueError("1.21.1 player float IDs must be an object")
    health = ids.get("health")
    absorption = ids.get("absorption")
    if (
        type(health) is not int
        or type(absorption) is not int
        or not 0 <= health <= 254
        or not 0 <= absorption <= 254
        or health == absorption
    ):
        raise ValueError("1.21.1 player health/absorption synchronized-data IDs are invalid")

    if not isinstance(catalog, dict) or catalog.get("data_version") != 3955:
        raise ValueError("1.21.1 damage catalog has the wrong DataVersion")
    definitions = catalog.get("types")
    if not isinstance(definitions, list) or not definitions:
        raise ValueError("1.21.1 damage catalog contains no damage types")
    known = set()
    for index, entry in enumerate(definitions):
        if not isinstance(entry, dict):
            raise ValueError(f"Malformed 1.21.1 damage definition at index {index}")
        name = entry.get("id")
        if not isinstance(name, str) or not name.startswith("minecraft:") or name in known:
            raise ValueError(f"Invalid or duplicate 1.21.1 damage type at index {index}")
        known.add(name)
        if not isinstance(entry.get("message_id"), str):
            raise ValueError(f"Damage type {name} has no message ID")
        bits = entry.get("exhaustion")
        if not isinstance(bits, str) or len(bits) != 8 or any(c not in "0123456789abcdef" for c in bits):
            raise ValueError(f"Damage type {name} has invalid exhaustion bits")
        if entry.get("scaling") not in (
            "never", "when_caused_by_living_non_player", "always"
        ):
            raise ValueError(f"Damage type {name} has invalid scaling")
        if entry.get("effects") not in (
            "hurt", "thorns", "drowning", "burning", "poking", "freezing"
        ):
            raise ValueError(f"Damage type {name} has invalid effects")
        if entry.get("death_message_type") not in (
            "default", "fall_variants", "intentional_game_design"
        ):
            raise ValueError(f"Damage type {name} has invalid death-message type")

    required = {"minecraft:fall", "minecraft:stalagmite", "minecraft:starve"}
    if not required <= known:
        raise ValueError(f"1.21.1 damage catalog lacks required types: {sorted(required - known)}")

    if not isinstance(tags, dict) or not tags:
        raise ValueError("1.21.1 damage tag bundle is missing or malformed")
    for name, raw in tags.items():
        if not isinstance(name, str) or not isinstance(raw, str):
            raise ValueError(f"Malformed 1.21.1 damage tag entry: {name!r}")
        definition = json.loads(raw)
        if not isinstance(definition, dict) or not isinstance(definition.get("values"), list):
            raise ValueError(f"Malformed damage tag resource: {name}")
        for value in definition["values"]:
            if isinstance(value, str):
                target = value
            elif isinstance(value, dict):
                target = value.get("id")
                required_entry = value.get("required", True)
                if type(required_entry) is not bool:
                    raise ValueError(f"Malformed required flag in damage tag {name}")
            else:
                raise ValueError(f"Malformed entry in damage tag {name}")
            if not isinstance(target, str) or not target:
                raise ValueError(f"Malformed target in damage tag {name}")

    return {
        "damage_types": len(definitions),
        "damage_tags": len(tags),
        "player_health_id": health,
        "player_absorption_id": absorption,
        "bytes": sum(
            (output / name).stat().st_size
            for name in ("player-float-ids.json", "damage-catalog.json", "damage-tags.json")
        ),
    }


def export(named_server_jar: Path, server_game_jar: Path, server_libraries: list[Path], output: Path) -> dict:
    named_server_jar = named_server_jar.resolve()
    server_game_jar = server_game_jar.resolve()
    output = output.resolve()
    if not named_server_jar.is_file() or not server_game_jar.is_file():
        raise ValueError("The mapped 1.21.1 server jar and original server-game jar are required")
    if not all(path.is_file() for path in server_libraries):
        raise ValueError("One or more verified 1.21.1 server libraries are missing")
    output.mkdir(parents=True, exist_ok=True)

    export_1_21_1_gameplay_facts.run_exporter(
        named_server_jar,
        server_libraries,
        SOURCE,
        EXPORTER,
        [str(output), str(server_game_jar)],
        output,
        "health",
    )
    tag_count = export_damage_tags(server_game_jar, output)
    summary = validate(output)
    if summary["damage_tags"] != tag_count:
        raise AssertionError("Damage tag export count changed during validation")
    print(
        f"Exported exact Minecraft 1.21.1 health resources: "
        f"{summary['damage_types']} damage types, {tag_count} damage tags, "
        f"player float IDs {summary['player_health_id']}/{summary['player_absorption_id']}"
    )
    return summary


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--named-server-jar", required=True, type=Path)
    parser.add_argument("--server-game-jar", required=True, type=Path)
    parser.add_argument("--library", action="append", default=[], type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    print(json.dumps(export(
        args.named_server_jar, args.server_game_jar, args.library, args.out
    ), indent=2))


if __name__ == "__main__":
    main()
