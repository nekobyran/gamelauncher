"""Apply native Windows settings to an existing Ikemen GO 1.0.0 bundle."""
import os
import json
import zipfile
from pathlib import Path
import re
import shutil
import sys
import subprocess

source = Path(sys.argv[1])
dest = Path(os.environ["CODEXMAX_RELEASE_DIR"])
with zipfile.ZipFile(source / "analysis/ikemen-go-v1.0.0/Ikemen_GO-v1.0.0-windows.zip") as archive:
    archive.extractall(dest)
for manifest in ("overlays-full.json", "overlays-full-r2.json"):
    for directory in json.loads((source / "ikemen-migration" / manifest).read_text(encoding="utf-8-sig")):
        shutil.copytree(directory, dest, dirs_exist_ok=True)
shutil.copytree(sys.argv[3], dest / "save", dirs_exist_ok=True)
for overlay in sys.argv[6:]:
    shutil.copytree(overlay, dest, dirs_exist_ok=True)


def settings(path, sections):
    text = path.read_text(encoding="utf-8-sig")
    for section, changes in sections.items():
        header = re.search(r"(?im)^\[" + re.escape(section) + r"\].*$", text)
        start = header.end()
        end = text.find("\n[", start)
        if end < 0:
            end = len(text)
        block = text[start:end]
        for key, value in changes.items():
            pattern = r"(?im)^(" + re.escape(key) + r"[ \t]*=[ \t]*)[^;\n]*"
            block, count = re.subn(pattern, lambda match: match[1] + value, block)
            if count != 1:
                raise ValueError(f"{section} {key} matched {count} entries")
        text = text[:start] + block + text[end:]
    path.write_text(text, encoding="utf-8")


# Ikemen GO SDL key names follow upstream src/input_sdl.go.
keys = "up down left right a b c x y z start".split()
settings(dest / "save/config.ini", {
    "Config": {"WindowTitle": "Touhu Vore", "Language": "zh", "VsScreenLoading": "1"},
    "Keys_P1": dict(zip(keys, "w s a d j k l u i o p".split()), w="e"),
    "Keys_P2": dict(zip(keys, "UP DOWN LEFT RIGHT KP_1 KP_2 KP_3 KP_4 KP_5 KP_6 KP_7".split()), d="KP_8", w="KP_9"),
})
sdl = Path(sys.argv[2])
shutil.copy2(sdl / "build/SDL2.dll", dest / "lib/SDL2.dll")
shutil.copy2(sdl / "SDL2-2.32.10/LICENSE.txt", dest / "lib/SDL2-LICENSE.txt")
font = dest / "font/zh-character-name.def"
font.with_name("zh-guide.def").write_text(
    font.read_text(encoding="utf-8").replace("18,18", "21,21"), encoding="utf-8")
system = dest / "data/big/system.def"
settings(system, {
    "Select Info": {"rows": "8", "columns": "12", "pos": "365,60",
                    "showemptyboxes": "0", "p2.cursor.startcell": "0,11",
                    "stage.pos": "1040,47"},
})
theme = system.read_text(encoding="utf-8")
theme = theme.replace("[Title Info]", """[Title Info]
menu.boxbg.visible = 0
menu.boxbg.col = 24, 15, 35
menu.boxbg.alpha = 218, 37""", 1)
theme = theme.replace("[Select Info]", """[Select Info]
teammenu.itemname.single = 单人
teammenu.itemname.simul = 同时上场
teammenu.itemname.turns = 轮流上场
teammenu.itemname.tag = 换人对战
title.arcade.text = 单人闯关
title.teamarcade.text = 组队闯关
title.teamcoop.text = 合作闯关
title.versus.text = 玩家对战
title.teamversus.text = 组队对战
title.versuscoop.text = 合作对战
title.training.text = 练习模式
title.survival.text = 生存模式
title.survivalcoop.text = 合作生存
title.watch.text = 观战模式
stage.random.text = 随机场景  按攻击键确认
stage.text = 场景 %i  %s  按攻击键确认""", 1)
theme = theme.replace("[VS Screen]", """[SelectBG Left Guide]
type = normal
spriteno = 905,0
start = -624,437
mask = 0

[SelectBG Right Guide]
type = normal
spriteno = 905,1
start = 8,437
mask = 0

[VS Screen]
loading.font = 7,0,0,255,255,255
loading.offset = 640,696
loading.text = "正在载入对战…"
loading.done.font = 7,0,0,255,255,255
loading.done.offset = 640,696
loading.done.text = "准备就绪"
loading.wait.font = 7,0,0,255,255,255
loading.wait.offset = 640,368
loading.wait.text = "正在载入对战…"
p1.name.num = 0
p2.name.num = 0""", 1)
system.write_text(theme, encoding="utf-8")
preview = Path(__file__).resolve().parents[2] / "project/ikemen-preview"
module = dest / "external/mods/mvp_showcase.lua"
parts = ["catalog.lua", "followups.lua", "toolbar.lua", "playback.lua", "session.lua", "guides.lua"]
module.write_text("\n".join((preview / part).read_text(encoding="utf-8") for part in parts),
                  encoding="utf-8")
shutil.copy2(preview / "preview.zss", dest / "data/preview.zss")
config = dest / "save/config.ini"
ini = config.read_text(encoding="utf-8")
ini, count = re.subn(r"(?im)^(States[ \t]*=[^\n;]*)",
                     lambda m: m[1] if "data/preview.zss" in m[1] else m[1] + ", data/preview.zss",
                     ini, count=1)
if not count:
    raise ValueError("Missing Common.States in config.ini")
config.write_text(ini, encoding="utf-8")
subprocess.run([sys.argv[4], dest / "data/big/touhu-vore-fullheight.sff"], check=True)
for script in ("Label-IkemenRoster.py", "Localize-IkemenSettings.py"):
    subprocess.run([sys.executable, Path(__file__).with_name(script), dest], check=True)
subprocess.run([Path(sys.argv[4]).with_name("split-portraits.exe"), sys.argv[5]], check=True)
subprocess.run([sys.executable, Path(__file__).with_name("Install-IkemenPortraits.py"), dest, sys.argv[5]], check=True)
