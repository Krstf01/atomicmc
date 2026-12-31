"""Build the plugins of an example and put them together with its files, ready to start.

    python tools/example_network.py <new folder>
    python tools/example_network.py --zip <file.zip>
    python tools/example_network.py --example thebridge <new folder>
"""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
# The folders in examples/, and the plugins each of them needs.
EXAMPLES = {
    "network": ("economy", "lobby-compass", "scoreboard", "shop", "spawn-protection"),
    "thebridge": ("auth", "thebridge"),
}
TARGET = "wasm32-unknown-unknown"


def assemble(example: str, folder: Path, build: bool) -> None:
    plugins = EXAMPLES[example]
    if build:
        packages = [word for name in plugins for word in ("-p", name)]
        subprocess.run(["cargo", "build", "--release", "--locked", "--target", TARGET, *packages], cwd=ROOT / "plugins", check=True)
    shutil.copytree(ROOT / "examples" / example, folder, dirs_exist_ok=False)
    (folder / "plugins").mkdir()
    for name in plugins:
        built = ROOT / "plugins/target" / TARGET / "release" / f"{name.replace('-', '_')}.wasm"
        shutil.copyfile(built, folder / "plugins" / f"{name}.wasm")
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        shutil.copyfile(ROOT / name, folder / name)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path, nargs="?", help="a folder that does not exist yet")
    parser.add_argument("--example", choices=EXAMPLES, default="network", help="which one of examples/")
    parser.add_argument("--zip", type=Path, help="write a zip file instead")
    parser.add_argument("--no-build", action="store_true", help="use the plugins as they were built before")
    args = parser.parse_args()
    if bool(args.folder) == bool(args.zip):
        parser.error("give either a folder or --zip")
    if args.folder:
        assemble(args.example, args.folder, not args.no_build)
        print(f"{args.folder} is ready. Start it with: atomic-server --root {args.folder}")
        return
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work) / args.example
        assemble(args.example, folder, not args.no_build)
        args.zip.parent.mkdir(parents=True, exist_ok=True)
        shutil.make_archive(str(args.zip.with_suffix("")), "zip", folder)
        print(args.zip)


if __name__ == "__main__":
    main()
