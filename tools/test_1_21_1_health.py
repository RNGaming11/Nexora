import json
import tempfile
import unittest
import zipfile
from pathlib import Path

from tools.export_1_21_1_health import export_damage_tags, validate


class HealthResources1211Tests(unittest.TestCase):
    def test_extracts_namespaced_damage_tags_and_validates_exports(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / "server-game.jar"
            output = root / "health"
            output.mkdir()
            with zipfile.ZipFile(archive, "w") as jar:
                jar.writestr(
                    "data/minecraft/tags/damage_type/bypasses_armor.json",
                    json.dumps({"values": ["minecraft:out_of_world"]}),
                )
                jar.writestr(
                    "data/example/tags/damage_type/custom.json",
                    json.dumps({"values": [{"id": "minecraft:fall", "required": False}]}),
                )

            (output / "player-float-ids.json").write_text(
                json.dumps({"health": 6, "absorption": 15}), encoding="utf-8"
            )
            (output / "damage-catalog.json").write_text(
                json.dumps({
                    "data_version": 3955,
                    "types": [
                        {
                            "id": name,
                            "message_id": name.split(":")[1],
                            "exhaustion": "00000000",
                            "scaling": "never",
                            "effects": "hurt",
                            "death_message_type": "default",
                        }
                        for name in (
                            "minecraft:fall",
                            "minecraft:stalagmite",
                            "minecraft:starve",
                        )
                    ],
                }),
                encoding="utf-8",
            )

            count = export_damage_tags(archive, output)
            self.assertEqual(count, 2)
            result = validate(output)
            self.assertEqual(result["damage_types"], 3)
            self.assertEqual(result["damage_tags"], 2)
            self.assertEqual(result["player_health_id"], 6)
            self.assertEqual(result["player_absorption_id"], 15)

            tags = json.loads((output / "damage-tags.json").read_text(encoding="utf-8"))
            self.assertEqual(set(tags), {"minecraft:bypasses_armor", "example:custom"})
            self.assertIn("minecraft:bypasses_armor", tags)
            self.assertIn("example:custom", tags)

    def test_rejects_server_jar_without_damage_tags(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / "server-game.jar"
            output = root / "health"
            output.mkdir()
            with zipfile.ZipFile(archive, "w") as jar:
                jar.writestr("data/minecraft/damage_type/fall.json", "{}")
            with self.assertRaisesRegex(ValueError, "contains no damage-type tags"):
                export_damage_tags(archive, output)


if __name__ == "__main__":
    unittest.main()
