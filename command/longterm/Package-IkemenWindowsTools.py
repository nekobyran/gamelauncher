"""Package redistributable Windows build tools, excluding engine and game data."""
from pathlib import Path
import sys
import tomllib
import zipfile

release, guide, registry, target = map(Path, sys.argv[1:])
project = Path(__file__).resolve().parents[2]
lock = (project / "project/ikemen-guide-bg/Cargo.lock").read_text(encoding="utf-8")
with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as archive:
    archive.write(guide, guide.name)
    archive.write(guide.with_name("split-portraits.exe"), "split-portraits.exe")
    archive.write(release / "lib/SDL2.dll", "lib/SDL2.dll")
    archive.write(release / "lib/SDL2-LICENSE.txt", "lib/SDL2-LICENSE.txt")
    for module in sorted((project / "project/ikemen-preview").iterdir()):
        if module.suffix in (".lua", ".zss"):
            archive.write(module, module.relative_to(project))
    archive.writestr("README.txt", """Windows build tools for the Ikemen GO 1.0.0 migration
The engine and game assets are not included.
The modified SDL 2.32.10 library disables IME composition for this game.
See command/longterm/Build-IkemenKeyboard.py for the source change.
ikemen-guide-bg.exe generates selection panel sprites for the migration tool.
split-portraits.exe separates transparent portrait sheets using layout.txt.
Build-IkemenWindows.py takes the migration directory, SDL build root, save
directory, guide executable, atlas directory and optional resource overlays.
Run it on a new output directory through the release builder.
""")
    for pkg in tomllib.loads(lock)["package"]:
        if "source" not in pkg:
            continue
        name = f"{pkg['name']}-{pkg['version']}"
        licenses = list((registry / name).glob("LICENSE*"))
        if not licenses:
            raise FileNotFoundError(name)
        for license_file in licenses:
            archive.write(license_file, f"licenses/{name}/{license_file.name}")
