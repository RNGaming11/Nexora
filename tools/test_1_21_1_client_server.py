#!/usr/bin/env python3
"""Join a local vanilla Minecraft 1.21.1 server with Nexora's protocol-767 client.

This test intentionally uses online-mode=false. It verifies the local/offline
identity path used by the desktop launcher; it does not pretend to test
Microsoft authentication or mod-loader compatibility.
"""

import argparse
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time


ROOT = Path(__file__).resolve().parents[1]
VERSION = "1.21.1"
PLAYER = "NexoraTest"


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class LoggedProcess:
    def __init__(self, command, cwd, env, log_path):
        self.log_path = Path(log_path)
        self.lines = []
        self.log = self.log_path.open("w", encoding="utf-8", errors="replace")
        self.process = subprocess.Popen(
            list(map(str, command)),
            cwd=cwd,
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        try:
            for line in self.process.stdout:
                line = line.rstrip("\r\n")
                self.lines.append(line)
                self.log.write(line + "\n")
                self.log.flush()
        finally:
            self.log.flush()

    def wait_for(self, pattern, timeout):
        regex = re.compile(pattern)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if any(regex.search(line) for line in self.lines):
                return
            code = self.process.poll()
            if code is not None:
                raise RuntimeError(
                    f"{self.log_path.name}: process exited with {code}:\n"
                    + "\n".join(self.lines[-50:])
                )
            time.sleep(0.1)
        raise TimeoutError(
            f"{self.log_path.name}: timed out waiting for {pattern!r}:\n"
            + "\n".join(self.lines[-50:])
        )

    def stop_server(self):
        if self.process.poll() is None:
            try:
                self.process.stdin.write("stop\n")
                self.process.stdin.flush()
                self.process.wait(timeout=90)
            except (BrokenPipeError, OSError, subprocess.TimeoutExpired):
                self.process.kill()
                self.process.wait(timeout=10)
        self.reader.join(timeout=10)
        self.log.close()


def load_prepared(directory):
    record = directory / "prepared.json"
    if not record.is_file():
        raise FileNotFoundError(
            f"Missing {record}. Run tools/prepare_1_21_1.py first."
        )
    paths = json.loads(record.read_text(encoding="utf-8"))["paths"]
    server_game = Path(paths["server_game"])
    server_libraries = [Path(path) for path in paths["server_libraries"]]
    missing = [path for path in [server_game, *server_libraries] if not path.is_file()]
    if missing:
        raise FileNotFoundError(
            "Prepared 1.21.1 server artifacts are missing:\n"
            + "\n".join(map(str, missing[:20]))
        )
    return server_game, server_libraries


def write_server_files(directory, port):
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "eula.txt").write_text("eula=true\n", encoding="ascii")
    properties = {
        "online-mode": "false",
        "server-ip": "127.0.0.1",
        "server-port": str(port),
        "enable-status": "true",
        "enable-query": "false",
        "enable-rcon": "false",
        "level-name": "world",
        "level-seed": "1211",
        "difficulty": "peaceful",
        "gamemode": "survival",
        "max-players": "5",
        "view-distance": "4",
        "simulation-distance": "4",
        "spawn-protection": "0",
        "sync-chunk-writes": "true",
    }
    (directory / "server.properties").write_text(
        "".join(f"{key}={value}\n" for key, value in properties.items()),
        encoding="ascii",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--client",
        type=Path,
        default=ROOT / "target" / "release" / (
            "horizon-client-1-21-1.exe" if os.name == "nt" else "horizon-client-1-21-1"
        ),
        help="built horizon-client-1-21-1 executable",
    )
    parser.add_argument(
        "--versions",
        type=Path,
        default=Path(os.environ.get("HORIZON_VERSIONS", ROOT / ".port-cache" / "versions")),
        help="version artifact cache (defaults to HORIZON_VERSIONS or .port-cache/versions)",
    )
    parser.add_argument("--java", default="java", help="Java 21 executable")
    parser.add_argument("--timeout", type=int, default=240)
    args = parser.parse_args()

    client = args.client.resolve()
    version_dir = (args.versions / VERSION).resolve()
    resources = version_dir / "runtime-resources"
    if not client.is_file():
        raise FileNotFoundError(f"Missing 1.21.1 client binary: {client}")
    if not resources.is_dir():
        raise FileNotFoundError(f"Missing prepared 1.21.1 runtime resources: {resources}")

    server_game, server_libraries = load_prepared(version_dir)
    classpath = os.pathsep.join(map(str, [server_game, *server_libraries]))
    port = free_port()

    with tempfile.TemporaryDirectory(prefix="nexora-1.21.1-server-") as temporary:
        root = Path(temporary)
        server_dir = root / "server"
        client_dir = root / "client"
        client_home = root / "client-home"
        client_dir.mkdir()
        client_home.mkdir()
        write_server_files(server_dir, port)

        server_env = dict(os.environ)
        server_env["JAVA_TOOL_OPTIONS"] = (
            server_env.get("JAVA_TOOL_OPTIONS", "") + " -Dfile.encoding=UTF-8"
        ).strip()
        server = LoggedProcess(
            [
                args.java,
                "-Xms512M",
                "-Xmx1G",
                "-Duser.timezone=UTC",
                "-cp",
                classpath,
                "net.minecraft.server.Main",
                "nogui",
            ],
            server_dir,
            server_env,
            root / "server.log",
        )

        client_log = root / "client.log"
        report = root / "client-report.json"
        client_env = dict(os.environ)
        client_env.update(
            {
                "HORIZON_NET_REPORT": str(report),
                "HORIZON_NO_AUDIO": "1",
                "HORIZON_NO_DISCORD": "1",
                "HORIZON_HOME": str(client_home),
                "HORIZON_LAUNCHER_HOME": str(root / "launcher-home"),
                "HORIZON_TELEMETRY_URL": "off",
            }
        )

        try:
            server.wait_for(r"Done \(", timeout=180)
            command = [
                client,
                "--resources",
                resources,
                "--render-distance",
                "2",
                "--server",
                f"127.0.0.1:{port}",
                "--name",
                PLAYER,
                "--offscreen",
                "--width",
                "640",
                "--height",
                "480",
                "--home",
                client_home,
            ]
            with client_log.open("w", encoding="utf-8", errors="replace") as client_output:
                completed = subprocess.run(
                    list(map(str, command)),
                    cwd=client_dir,
                    env=client_env,
                    stdout=client_output,
                    stderr=subprocess.STDOUT,
                    timeout=args.timeout,
                    check=False,
                )
            if completed.returncode != 0:
                raise RuntimeError(
                    f"1.21.1 client exited with {completed.returncode}:\n"
                    + client_log.read_text(encoding="utf-8", errors="replace")[-12000:]
                )
            if not report.is_file():
                raise RuntimeError(
                    "The client exited without its multiplayer report:\n"
                    + client_log.read_text(encoding="utf-8", errors="replace")[-12000:]
                )
            result = json.loads(report.read_text(encoding="utf-8"))
            if result.get("error"):
                raise RuntimeError(f"Client network harness failed: {result['error']}")
            if result.get("position") is None:
                raise RuntimeError(f"Client never received its spawn position: {result}")
            if not isinstance(result.get("chunks"), int) or result["chunks"] < 1:
                raise RuntimeError(f"Client received no world chunks: {result}")
            chat = result.get("chat", [])
            if not any("hello from the horizon client" in line for line in chat):
                raise RuntimeError(f"Client chat round-trip failed: {chat!r}")
            if not any("There are 1 of a max of 5 players online" in line for line in chat):
                raise RuntimeError(f"/list response was not received: {chat!r}")

            server.wait_for(rf"{PLAYER} left the game", timeout=60)
            print(
                "Minecraft 1.21.1 vanilla server join: PASS\n"
                f"Spawn position: {result['position']}\n"
                f"Chunks received: {result['chunks']}\n"
                "Chat and /list round-trips: PASS\n"
                "Clean disconnect: PASS\n"
                "Authentication mode: offline-mode server"
            )
        finally:
            server.stop_server()


if __name__ == "__main__":
    try:
        main()
    except (FileNotFoundError, RuntimeError, TimeoutError, ValueError, subprocess.TimeoutExpired) as error:
        sys.exit(f"1.21.1 client/server test: {error}")
