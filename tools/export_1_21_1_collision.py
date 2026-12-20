#!/usr/bin/env python3
"""Export cached collision shapes and occlusion definitions using vanilla 1.21.1."""

import json
from pathlib import Path

try:
    from . import export_1_21_1_gameplay_facts
except ImportError:
    import export_1_21_1_gameplay_facts


EXPORTER = "dev.horizonlab.parity.Vanilla1211CollisionExporter"
SOURCE = (
    Path(__file__).resolve().parents[1]
    / "tools/java/dev/horizonlab/parity/Vanilla1211CollisionExporter.java"
)


def export(named_server_jar: Path, server_libraries: list[Path], output: Path) -> dict:
    named_server_jar = named_server_jar.resolve()
    output = output.resolve()
    if not named_server_jar.is_file():
        raise ValueError("The mapped official Minecraft 1.21.1 server jar is required")
    if not all(path.is_file() for path in server_libraries):
        raise ValueError("One or more verified Minecraft 1.21.1 server libraries are missing")

    output.mkdir(parents=True, exist_ok=True)
    export_1_21_1_gameplay_facts.run_exporter(
        named_server_jar,
        server_libraries,
        SOURCE,
        EXPORTER,
        [str(output)],
        output,
        "collision",
        "2G",
    )
    files = {}
    for name in ("cached-collision.nbt", "occlusion.nbt"):
        path = output / name
        if not path.is_file() or path.stat().st_size < 16:
            raise ValueError(f"The 1.21.1 collision exporter did not create {name}")
        files[name] = {"bytes": path.stat().st_size}

    render_path = output / "render-definitions.json"
    if not render_path.is_file():
        raise ValueError("The 1.21.1 collision exporter did not create render-definitions.json")
    render_definitions = json.loads(render_path.read_text(encoding="utf-8"))
    rules = {"never", "same_block", "bars", "leaves", "liquid", "mangrove_roots"}
    if not isinstance(render_definitions, dict) or not render_definitions:
        raise ValueError("The 1.21.1 render definitions are empty or malformed")
    for name, definition in render_definitions.items():
        if (
            not isinstance(name, str)
            or not isinstance(definition, dict)
            or definition.get("rule") not in rules
            or type(definition.get("can_occlude")) is not bool
            or type(definition.get("bars_tag")) is not bool
            or type(definition.get("default")) is not int
            or not isinstance(definition.get("states"), list)
            or not definition["states"]
            or any(type(state_id) is not int for state_id in definition["states"])
            or definition["default"] not in definition["states"]
        ):
            raise ValueError(f"Malformed 1.21.1 render definition for {name}")
    files["render-definitions.json"] = {
        "bytes": render_path.stat().st_size,
        "blocks": len(render_definitions),
    }
    print(
        "Exported exact Minecraft 1.21.1 collision, occlusion and "
        f"face visibility data for {len(render_definitions)} blocks"
    )
    return {"files": files, "render_definition_count": len(render_definitions)}


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--named-server-jar", required=True, type=Path)
    parser.add_argument("--library", action="append", default=[], type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    print(json.dumps(export(args.named_server_jar, args.library, args.out), indent=2))


if __name__ == "__main__":
    main()
