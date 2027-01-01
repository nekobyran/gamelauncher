"""Rebase a compact Windows distribution onto a matching Ikemen GO engine kit."""
import argparse
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
PREVIEW = HERE.parents[1] / "project/ikemen-preview"


def configure(path):
    text = path.read_text(encoding="utf-8-sig")
    # Current upstream loads the roster in parallel. Its old mode switch is gone.
    text = re.sub(r"(?ms)^; Boot preload behavior[^\n]*\n(?:;[^\n]*\n)*BootLoadingMode[ \t]*=[^\n]*\n",
                  "", text)
    if re.search(r"(?m)^BootLoadingMode\s*=", text):
        raise ValueError("Unexpected boot mode section")
    text = re.sub(r"(?m)^Rollback\.LogsEnabled[ \t]*=[^\n]*\n", "", text)
    text = text.replace("[Video]\n", "[Video]\nFontTextureAtlasSize = 512\n", 1)
    path.write_text(text, encoding="utf-8", newline="\n")


def copy_bundle(compact, dest, staging):
    # Stage immutable large content without another multi-gigabyte copy. Never
    # link scripts, definitions, settings, user files or any replaced library.
    def transfer(source, target):
        origin = Path(source)
        if (staging and origin.relative_to(compact).parts[0] in {"chars", "stages", "sound"}
                and origin.suffix.lower() in {".sff", ".snd", ".mp3", ".wav"}):
            os.link(origin, target)
            return target
        return shutil.copy2(source, target)

    def exclude(folder, names):
        return {"save", "lib", ".codexmax-release", "Ikemen_GO.exe"} if Path(folder) == compact else set()

    shutil.copytree(compact, dest, dirs_exist_ok=True, copy_function=transfer, ignore=exclude)
    (dest / "save").mkdir(exist_ok=True)
    shutil.copy2(compact / "save/config.ini", dest / "save/config.ini")
    configure(dest / "save/config.ini")


def apply_runtime(compact, upstream, binary, dest):
    # Keep the motif, HUD, roster, common preview states and customized SDL2
    # keyboard build. SDL3 is only required by upstream's SDL2-compat shim.
    for file in ("LICENSES.txt", "README.md", "external/gamecontrollerdb.txt"):
        shutil.copy2(upstream / file, dest / file)
    for folder in ("external/script", "external/shaders", "data/gofx"):
        shutil.copytree(upstream / folder, dest / folder, dirs_exist_ok=True)
    for file in (upstream / "data").iterdir():
        if file.suffix == ".zss" or file.name in {
            "common.air", "common.cmd", "common.const", "system.base.def", "glyphs.sff"
        }:
            shutil.copy2(file, dest / "data" / file.name)
    (dest / "lib").mkdir(exist_ok=True)
    for dll in (upstream / "lib").glob("*.dll"):
        if dll.name not in {"SDL2.dll", "SDL3.dll"}:
            shutil.copy2(dll, dest / "lib")
    for filename in ("SDL2.dll", "SDL2-LICENSE.txt"):
        shutil.copy2(compact / "lib" / filename, dest / "lib")
    shutil.copy2(binary / "Ikemen_GO.exe", dest)
    if binary != upstream:
        for filename in ("BEEP-LICENSE.txt", "IKEMEN-LICENCE.txt", "SPRITE-PNG-LICENSES.txt",
                         "GO-MP3-LICENSE.txt", "GOPHER-LUA-LICENSE.txt"):
            shutil.copy2(binary / filename, dest)
        subprocess.run([binary / "sff-index.exe", dest / "chars"], check=True)
    runpy.run_path(str(HERE / "Localize-IkemenSettings.py"))["localize"](dest)
    runpy.run_path(str(HERE / "Install-IkemenPortraits.py"))["upgrade_installed_module"](dest)
    modules = ("catalog", "followups", "toolbar", "playback", "session", "guides")
    lua = "\n".join((PREVIEW / f"{name}.lua").read_text(encoding="utf-8") for name in modules)
    (dest / "external/mods/mvp_showcase.lua").write_text(lua, encoding="utf-8", newline="\n")
    shutil.copy2(PREVIEW / "preview.zss", dest / "data")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compact", type=Path, required=True)
    parser.add_argument("--upstream", type=Path, required=True)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=os.getenv("CODEXMAX_RELEASE_DIR"))
    parser.add_argument("--stage", action="store_true")
    parser.add_argument("--smoke-stage", type=Path)
    args = parser.parse_args()
    dest = args.output.resolve()
    if dest.exists() and any(p.name != ".codexmax-release" for p in dest.iterdir()):
        raise FileExistsError(dest)
    (args.engine / "Ikemen_GO.exe").resolve(strict=True)
    if args.smoke_stage:
        # Exercise the new executable against a private copy of the full roster
        # before assembling a release. Never include the benchmark mod in it.
        subprocess.run([sys.executable, "-X", "utf8", "-u",
                        HERE.parents[1] / "test/longterm/Measure-IkemenWindows.py",
                        args.smoke_stage, "desktop-verified", "--exe", args.engine / "Ikemen_GO.exe",
                        "--config", args.compact / "save/config.ini"],
                       check=True)
    compact = args.compact.resolve()
    # The Android and archive jobs consume this directory. Publish the nested
    # release directory in one rename, only after the index and Lua files exist.
    target = dest
    if args.smoke_stage and not dest.exists() and os.getenv("CODEXMAX_RELEASE_DIR"):
        release = Path(os.environ["CODEXMAX_RELEASE_DIR"]).resolve(strict=True)
        if not dest.parent.samefile(release):
            raise ValueError("Expected a direct child of the managed release directory")
        target = dest.with_name(dest.name + ".assembling")
        target.mkdir()
    copy_bundle(compact, target, args.stage)
    apply_runtime(compact, args.upstream.resolve(), args.engine.resolve(), target)
    if target != dest:
        if not target.resolve(strict=True).parent.samefile(release) or not dest.resolve().parent.samefile(release):
            raise ValueError("Staged output moved outside the release directory")
        target.rename(dest)
    print("Windows resources", dest, flush=True)


if __name__ == "__main__":
    main()
