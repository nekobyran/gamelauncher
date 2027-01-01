"""Compare shipped binaries on a fresh private stage, with the same files resident."""
import datetime as dt
import os
from pathlib import Path
import shutil
import subprocess
import sys

old = Path(sys.argv[1]).resolve(strict=True)
candidate = Path(sys.argv[2]).resolve(strict=True)
measure = Path(__file__).resolve().parents[2] / "test/longterm/Measure-IkemenWindows.py"
stage = measure.parents[1] / "shortterm/ikemen-compare" / dt.datetime.now().strftime("%Y%m%d-%H%M%S-%f")
if stage.resolve() != stage:
    raise ValueError("The comparison stage must be local to the test directory")

def omit(folder, names):
    return {"save", "Ikemen_GO.exe", ".codexmax-release"} if Path(folder) == old else set()

def transfer(source, target):
    path = Path(source)
    if (path.relative_to(old).parts[0] in {"chars", "stages", "sound"}
            and path.suffix.lower() in {".sff", ".snd", ".mp3", ".wav"}):
        os.link(path, target)
        return target
    return shutil.copy2(path, target)

print("Private stage", stage, flush=True)
shutil.copytree(old, stage, ignore=omit, copy_function=transfer)
buf = bytearray(1024 * 1024)
for label, binary in [("nvme-r25", candidate), ("nvme-r24", old / "Ikemen_GO.exe")]:
    # Keep per-run save state separate. Do not copy the user's save folder.
    save = stage / "save"
    if save.exists():
        history = stage / "measured-save"
        if not save.resolve().is_relative_to(stage.resolve()) or not history.resolve().is_relative_to(stage.resolve()):
            raise ValueError("Invalid probe directory")
        save.rename(history)
    save.mkdir()
    shutil.copy2(old / "save/config.ini", save)
    shutil.copyfile(binary, stage / "Ikemen_GO.exe")
    size = 0
    for path in stage.rglob("*"):
        if path.is_file() and "measured-save" not in path.parts:
            with path.open("rb") as stream:
                while n := stream.readinto(buf):
                    size += n
    print(label, "pre-read bytes", size, flush=True)
    subprocess.run([sys.executable, "-X", "utf8", "-B", "-u", str(measure), str(stage), label], check=True)
