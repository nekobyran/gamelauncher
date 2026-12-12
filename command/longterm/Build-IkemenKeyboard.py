"""Build a game-only SDL2.dll from https://github.com/libsdl-org/SDL/releases/tag/release-2.32.10 (zlib)."""
import os
from pathlib import Path
import subprocess
import sys

root = Path(sys.argv[1]).resolve()
src = root / "SDL2-2.32.10"
out = root / "build"
keyboard = src / "src/video/windows/SDL_windowskeyboard.c"
original = "        IME_Enable(videodata, hwnd);"
modified = "        IME_Disable(videodata, hwnd); /* Modified for keyboard-only game input. */"
code = keyboard.read_text(encoding="utf-8")
if original in code:
    keyboard.write_text(code.replace(original, modified, 1), encoding="utf-8")
elif modified not in code:
    raise ValueError("Expected SDL 2.32.10 Windows text input implementation")

vcvars = Path(sys.argv[2]).resolve()
env = subprocess.check_output(f'call "{vcvars}" >nul && set', shell=True)
for line in os.fsdecode(env).splitlines():
    key, sep, value = line.partition("=")
    if key and sep:
        os.environ[key] = value
subprocess.run(["cmake", "-G", "Ninja", "-S", src, "-B", out,
                "-DCMAKE_BUILD_TYPE=Release", "-DSDL_SHARED=ON", "-DSDL_STATIC=OFF",
                "-DSDL_TEST=OFF", "-DSDL_TESTS=OFF"], check=True)
subprocess.run(["cmake", "--build", out, "--target", "SDL2", "--parallel", "5"], check=True)
