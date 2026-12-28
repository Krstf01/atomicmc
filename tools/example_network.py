"""Build the reference plugins and put them together with examples/network, ready to start.

    python tools/example_network.py <new folder>
    python tools/example_network.py --zip <file.zip>
"""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
PLUGINS = ("economy", "lobby-compass", "scoreboard", "shop", "spawn-protection")
TARGET = "wasm32-unknown-unknown"


def assemble(folder: Path, build: bool) -> None:
    if build:
        packages = [word for name in PLUGINS for word in ("-p", name)]
        subprocess.run(["cargo", "build", "--release", "--locked", "--target", TARGET, *packages], cwd=ROOT / "plugins", check=True)
    shutil.copytree(ROOT / "examples/network", folder, dirs_exist_ok=False)
    (folder / "plugins").mkdir()
    for name in PLUGINS:
        built = ROOT / "plugins/target" / TARGET / "release" / f"{name.replace('-', '_')}.wasm"
        shutil.copyfile(built, folder / "plugins" / f"{name}.wasm")
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        shutil.copyfile(ROOT / name, folder / name)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path, nargs="?", help="a folder that does not exist yet")
    parser.add_argument("--zip", type=Path, help="write a zip file instead")
    parser.add_argument("--no-build", action="store_true", help="use the plugins as they were built before")
    args = parser.parse_args()
    if bool(args.folder) == bool(args.zip):
        parser.error("give either a folder or --zip")
    if args.folder:
        assemble(args.folder, not args.no_build)
        print(f"{args.folder} is ready. Start it with: atomic-server --root {args.folder}")
        return
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work) / "network"
        assemble(folder, not args.no_build)
        args.zip.parent.mkdir(parents=True, exist_ok=True)
        shutil.make_archive(str(args.zip.with_suffix("")), "zip", folder)
        print(args.zip)


if __name__ == "__main__":
    main()
