"""AtomicMC-specific acceptance test. Does not read or write Paper goldens."""

import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time
import tomllib
import unittest

from harness import mc_protocol as mc


ROOT = Path(__file__).resolve().parent.parent
BIN = Path(os.environ.get("PARITY_ATOMIC_BIN", ROOT / "target/fast/atomic-server.exe")).resolve()
HOST = "127.0.0.1"
ADMIN = "LayoutAdmin"
PORT = int(os.environ.get("ATOMIC_LAYOUT_TEST_PORT", "28980"))
METRICS = PORT + 1


class Client(mc.ProtocolClient):
    logins = 0
    configuring = False
    command_tree = b""

    def _handle_play_packet(self, packet, payload):
        if packet == 0x6F and not self.configuring:  # Start Configuration (Play CB)
            self.configuring = True
            self._send_packet(0x0F)  # Acknowledge Configuration (Play SB)
        elif self.configuring:
            if packet == mc.CFG_CB_KNOWN_PACKS:
                packs = mc.pack_varint(1) + b"".join(
                    map(mc.pack_str, ("minecraft", "core", mc.MC_VERSION))
                )
                self._send_packet(mc.CFG_SB_KNOWN_PACKS, packs)
            elif packet == mc.CFG_CB_FINISH:
                self._send_packet(mc.CFG_SB_FINISH)
                self.chunks.clear()
                self.blocks_seen.clear()
                self.entities.clear()
                self.player_inventory = [None] * 46
                self.configuring = False
        else:
            if packet == mc.CB_LOGIN:
                self.logins += 1
            if packet == 0x10:  # Commands (Play CB)
                self.command_tree = payload
            super()._handle_play_packet(packet, payload)

    def has_item(self, item):
        return any(slot and slot["item"] == f"minecraft:{item}" for slot in self.player_inventory)


class LayoutTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(prefix="atomic-layout-")
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.server = None
        self.clients = []
        self.addCleanup(self.stop)

    def cmd(self, *args):
        return [str(BIN), "--root", str(self.root), *args]

    def run_cli(self, *args, success=True):
        result = subprocess.run(self.cmd(*args), capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def start(self, *args):
        log = self.root / "test-console.log"
        with log.open("w", encoding="utf-8") as output:
            self.server = subprocess.Popen(
                self.cmd("--bind", f"{HOST}:{PORT}", "--metrics-bind", f"{HOST}:{METRICS}", "--no-mobs", *args),
                stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT, text=True,
            )
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline and self.server.poll() is None:
            if " ready in " in log.read_text(encoding="utf-8"):
                return
            time.sleep(0.05)
        self.fail(f"Server failed to start.\n{log.read_text(encoding='utf-8')}")

    def stop(self):
        for client in self.clients:
            client.close()
        self.clients.clear()
        if self.server is not None:
            proc, self.server = self.server, None
            try:
                if proc.poll() is None:
                    proc.communicate("stop\n", timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.communicate()
                raise
            self.assertEqual(proc.returncode, 0)

    def connect(self, name=ADMIN, virtual_host="any-address.example"):
        client = Client.connect(HOST, PORT, name, virtual_host=virtual_host, timeout=20)
        self.clients.append(client)
        return client

    def assert_duplicate_rejected(self):
        with socket.create_connection((HOST, PORT), timeout=3) as sock:
            duplicate = Client(sock, ADMIN)
            duplicate._send_packet(0, mc.pack_varint(mc.PROTOCOL_VERSION) + mc.pack_str(HOST)
                                   + struct.pack(">H", PORT) + mc.pack_varint(2))
            duplicate._send_packet(mc.LOGIN_SB_HELLO, mc.pack_str(ADMIN) + duplicate.uuid.bytes)
            packet, payload = duplicate._recv_packet(timeout=3)
            if packet == mc.LOGIN_CB_COMPRESSION:
                duplicate.compression = mc.PacketReader(payload).read_varint()
                packet, payload = duplicate._recv_packet(timeout=3)
            self.assertEqual(packet, mc.LOGIN_CB_FINISHED)
            duplicate._send_packet(mc.LOGIN_SB_ACK)
            packet, payload = duplicate._recv_packet(timeout=3)
            self.assertEqual(packet, mc.CFG_CB_DISCONNECT)
            self.assertIn(b"already connected", payload)

    def wait(self, client, predicate, description):
        self.assertTrue(client.drain_until(predicate, timeout=8), f"{description}: {client.chat_log[-8:]}")

    def command(self, client, command, expected):
        client.clear_capture()
        client.send_command(command)
        self.wait(client, lambda c: any(expected in msg for msg in c.chat_log), command)

    def switch(self, client, command, destination):
        count = client.logins
        sock = client.sock
        self.command(client, command, f"Joined Instance {destination}")
        self.assertEqual(client.logins, count + 1)
        self.assertIs(client.sock, sock)
        self.assertFalse(client._closed)

    def install_service(self, name, routing, instances):
        service = self.root / "services" / name
        for instance, settings in instances.items():
            path = service / "instances" / instance
            path.mkdir(parents=True)
            gameplay = '[gameplay]\nlevel_type = "flat"\ndifficulty = "peaceful"\n' + settings
            (path / "instance.toml").write_text(gameplay, encoding="utf-8")
        config = f'routing = "{routing}"\n'
        if routing == "fixed":
            config += f'instance = "{next(iter(instances))}"\n'
        (service / "service.toml").write_text(config, encoding="utf-8")

    def test_legacy_hostname_alias_resolves_once(self):
        data = self.root / "legacy"
        data.mkdir()
        (data / "aliases.json").write_text(json.dumps({
            "entries": [["join.example", "primary.example"], ["primary.example", "other.example"]]
        }), encoding="utf-8")
        self.start("--data-dir", str(data), "--level-type", "flat")
        player = self.connect(virtual_host="join.example")
        player.send_command("give @s diamond")
        self.wait(player, lambda c: c.has_item("diamond"), "Received inventory on legacy virtual host")
        self.stop()
        self.assertTrue((data / "tenants/primary.example/.atomic/survival.json").is_file())
        self.assertFalse((data / "tenants/other.example").exists())

    def test_scaffold_upgrade_transfer_and_restart(self):
        self.start()
        config = self.root / "server.toml"
        self.assertTrue(config.is_file())
        self.assertFalse((self.root / "services").exists())
        for folder in ("plugins", "scripts", "worlds/survival", "state", "logs"):
            self.assertTrue((self.root / folder).is_dir())
        self.assertIn("ready", (self.root / "logs/atomic-server.log").read_text(encoding="utf-8"))
        self.assertIn("Stop the server", self.run_cli("upgrade", success=False))
        self.stop()

        updated = (
            config.read_text(encoding="utf-8").replace('level_type = "normal"', 'level_type = "flat"')
            .replace('difficulty = "normal"', 'difficulty = "peaceful"')
            .replace("operators = []", f'operators = ["{ADMIN}"]')
            .replace("whitelist = false", "whitelist = true")
            .replace('motd = "An AtomicMC Server"', 'motd = "Phase One Survival"')
        )
        config.write_text(updated, encoding="utf-8")
        (self.root / "plugins/claims.wasm").write_bytes(b"fixture")
        (self.root / "scripts/welcome.sk").write_text("# fixture", encoding="utf-8")
        self.start()
        admin = self.connect()
        self.assertNotIn(b"\x08instance", admin.command_tree)
        self.assertEqual(admin.view_distance, 4)
        self.command(admin, "whitelist add LayoutGuest", "LayoutGuest")
        self.command(admin, "whitelist add LayoutStaff", "LayoutStaff")
        admin.send_command("give @s diamond 3")
        self.wait(admin, lambda c: c.has_item("diamond"), "Received standalone inventory")
        x, y, z = (int(value) for value in admin.pos)
        x += 2
        self.command(admin, f"setblock {x} {y} {z} diamond_block", "commands.setblock.success")
        self.wait(admin, lambda c: c.get_block_from_chunks(x, y, z) == "minecraft:diamond_block", "Placed standalone block")
        self.command(admin, f"tp @s {x + 1.5} {y} {z + 0.5}", "commands.teleport.success")
        self.wait(admin, lambda c: c.pos == (x + 1.5, y, z + 0.5), "Teleported in standalone")
        survival_position = admin.pos
        self.stop()
        self.start()
        admin = self.connect()
        self.assertEqual(admin.pos, survival_position)
        self.assertTrue(admin.has_item("diamond"))
        self.assertEqual(config.read_text(encoding="utf-8"), updated)
        self.stop()
        print("PASS first boot, operator/whitelist, edited settings, standalone restart", flush=True)

        self.assertIn("survival/main", self.run_cli("upgrade", "--preview"))
        self.assertTrue(config.exists())
        self.assertFalse((self.root / "network.toml").exists())
        self.run_cli("upgrade")
        self.assertFalse(config.exists())
        self.assertEqual((self.root / "state/standalone-server.toml").read_text(encoding="utf-8"), updated)
        main = self.root / "services/survival/instances/main"
        self.assertTrue((main / "plugins/claims.wasm").is_file())
        self.assertTrue((main / "scripts/welcome.sk").is_file())
        self.assertFalse((self.root / "plugins/claims.wasm").exists())
        network = tomllib.loads((self.root / "network.toml").read_text(encoding="utf-8"))
        self.assertEqual(network["entry_service"], "survival")
        self.assertEqual(network["operators"], [ADMIN])
        network_path = self.root / "network.toml"
        network_path.write_text(
            network_path.read_text(encoding="utf-8").replace(
                f'operators = ["{ADMIN}"]', f'operators = ["{ADMIN}", "LayoutStaff"]'
            ),
            encoding="utf-8",
        )
        self.install_service("lobby", "fewest_players", {"a": f'max_players = 1\noperators = ["{ADMIN}"]\n', "b": ""})
        self.install_service("locked", "fixed", {"main": "whitelist = true\n"})
        self.install_service("random", "random", {"main": ""})
        self.start()
        admin = self.connect()
        guest = self.connect("LayoutGuest", virtual_host="lobby")
        staff = self.connect("LayoutStaff")
        self.assert_duplicate_rejected()
        self.assertEqual(admin.pos, survival_position)
        self.assertTrue(admin.has_item("diamond"))
        self.wait(admin, lambda c: c.get_block_from_chunks(x, y, z) == "minecraft:diamond_block", "Migrated standalone block")
        self.assertIn(b"\x08instance", admin.command_tree)
        self.assertIn(b"\x06server", admin.command_tree)
        self.assertNotIn(b"\x08instance", guest.command_tree)
        self.command(guest, "instance lobby", "Network operator")
        self.assertEqual(guest.logins, 1)
        self.command(admin, "instance locked/main", "not whitelisted")
        self.command(admin, "server unknown", "Unknown Instance")
        self.command(admin, "instance", "Current Instance: survival/main")
        admin._send_packet(mc.SB_COMMAND_SUGGESTION, mc.pack_varint(71) + mc.pack_str("/server lob"))
        self.wait(admin, lambda c: any(e.get("id") == 71 and ("lobby/b", None) in e.get("list", []) for e in c.events), "Wire suggestions")
        self.command(admin, "tp @s LayoutGuest", "commands.teleport.success")
        self.command(admin, f"tp @s {survival_position[0]} {survival_position[1]} {survival_position[2]}", "commands.teleport.success")
        self.wait(admin, lambda c: c.pos == survival_position, "Restored test position")
        print("PASS upgrade preserved worlds, settings, extensions, inventory, position and access lists", flush=True)

        self.switch(admin, "instance lobby", "lobby/a")
        self.command(staff, "instance lobby/a", "Server is full")
        self.assertEqual(staff.logins, 1)
        self.assertFalse(admin.has_item("diamond"))
        self.wait(admin, lambda c: c.get_block_from_chunks(x, y, z) == "minecraft:air", "Lobby does not inherit survival blocks")
        self.command(admin, "instance lobby/a", "already in that Instance")
        self.switch(admin, "server lobby", "lobby/b")
        self.assertNotIn(b"\x04give", admin.command_tree)
        self.switch(admin, "instance random", "random/main")
        self.switch(admin, "instance survival/main", "survival/main")
        self.assertTrue(admin.has_item("diamond"))
        self.assertEqual(admin.pos, survival_position)
        # A player in another Instance must never be selectable through vanilla teleport.
        self.switch(admin, "instance lobby/a", "lobby/a")
        self.command(admin, "tp @s LayoutGuest", "argument.entity.notfound.entity")
        self.switch(admin, "server survival", "survival/main")
        print("PASS operator gate, same TCP, fixed/fewest/random, alias, suggestions and Instance-scoped /tp", flush=True)
        self.stop()
        self.start()
        admin = self.connect()
        self.assertEqual(admin.pos, survival_position)
        self.assertTrue(admin.has_item("diamond"))
        self.wait(admin, lambda c: c.get_block_from_chunks(x, y, z) == "minecraft:diamond_block", "Block after network restart")
        self.switch(admin, "instance lobby/b", "lobby/b")
        self.switch(admin, "server survival", "survival/main")
        self.assertTrue(admin.has_item("diamond"))
        admin.send_command("execute in minecraft:the_nether run tp @s 2.5 100 2.5")
        self.wait(admin, lambda c: c.dimension == "minecraft:the_nether"
                  and c.pos == (2.5, 100.0, 2.5), "Reached the Nether in survival")
        self.switch(admin, "server lobby/b", "lobby/b")
        self.assertEqual(admin.dimension, "minecraft:overworld")
        self.switch(admin, "instance survival", "survival/main")
        self.assertEqual(admin.dimension, "minecraft:the_nether")
        self.assertEqual(admin.pos, (2.5, 100.0, 2.5))
        self.assertTrue(admin.has_item("diamond"))
        self.stop()
        print("PASS Network restart, repeat transfer, and per-Instance dimension restoration", flush=True)

        marker = self.root / "state/upgrade-in-progress"
        marker.touch()
        self.assertIn("Layout upgrade is incomplete", self.run_cli(success=False))
        self.run_cli("upgrade")
        self.assertFalse(marker.exists())

        config.write_text(updated, encoding="utf-8")
        self.assertIn("Both server.toml and network.toml", self.run_cli(success=False))
        config.unlink()
        instance = self.root / "services/lobby/instances/a/instance.toml"
        instance.write_text('storage_id = "standalone"\n' + instance.read_text(encoding="utf-8"), encoding="utf-8")
        self.assertIn("duplicate storage_id", self.run_cli(success=False))
        print("PASS ambiguous layout and duplicate storage ID rejected", flush=True)


if __name__ == "__main__":
    unittest.main(verbosity=2)
