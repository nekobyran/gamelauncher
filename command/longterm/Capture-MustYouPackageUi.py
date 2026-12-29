"""Capture the real Windows client via UI Automation and PrintWindow.
Use a separate settings directory. Never send global mouse or keyboard input."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import uuid

from ctypes import wintypes
import win32api
import win32con
import win32gui
import win32process
import win32ui
from PIL import Image
import psutil
import uiautomation as automation
from MustYouUiRoutes import CATEGORIES, SUBPAGES

ROOT = Path(__file__).resolve().parents[2]
CONTROLLER = Path.home() / ".codex/skills/desktop-control-for-windows/scripts/ui_control.py"


def control(*args):
    result = subprocess.run(
        [sys.executable, "-X", "utf8", str(CONTROLLER), *args],
        capture_output=True, encoding="utf-8", creationflags=subprocess.CREATE_NO_WINDOW,
    )
    if result.returncode:
        raise RuntimeError("Windows UI controller could not complete the requested action")
    return json.loads(result.stdout)


def window(process):
    found = []
    def collect(hwnd, _):
        if (win32process.GetWindowThreadProcessId(hwnd)[1] == process.pid
                and win32gui.IsWindowVisible(hwnd)
                and win32gui.GetWindowText(hwnd) == "Game Launcher"):
            found.append(hwnd)
    stop = time.monotonic() + 40
    while process.poll() is None and time.monotonic() < stop:
        win32gui.EnumWindows(collect, None)
        if found:
            return found[0]
        time.sleep(.12)
    raise RuntimeError("The isolated launcher did not create its main window")


def capture(hwnd, width, height, path):
    dc = win32gui.GetWindowDC(hwnd)
    src = win32ui.CreateDCFromHandle(dc)
    dest = src.CreateCompatibleDC()
    bmp = win32ui.CreateBitmap()
    try:
        bmp.CreateCompatibleBitmap(src, width, height)
        previous = dest.SelectObject(bmp)
        print_window = ctypes.windll.user32.PrintWindow
        print_window.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]
        if not print_window(hwnd, dest.GetSafeHdc(), 3):
            raise RuntimeError("PrintWindow cannot read the application client")
        image = Image.frombuffer("RGB", (width, height), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1)
        if all(a == b for a, b in image.getextrema()):
            raise RuntimeError("The application returned a blank frame")
        image.save(path, format="PNG")
        dest.SelectObject(previous)
    finally:
        win32gui.DeleteObject(bmp.GetHandle())
        dest.DeleteDC()
        src.DeleteDC()
        win32gui.ReleaseDC(hwnd, dc)


def register(name):
    path = ROOT / "test/longterm" / name
    if not path.exists():
        subprocess.run(["D:/vibecoding/command/codexmax.exe", "workspace", "create", "--root", str(ROOT),
                        "--area", "test", "--lifecycle", "longterm", "--name", name,
                        "--content", "Must You UI", "--confirm"], check=True, stdout=subprocess.DEVNULL)
    return path


def record(hwnd, stem, opened):
    _, _, width, height = win32gui.GetClientRect(hwnd)
    x, y = win32gui.ClientToScreen(hwnd, (0, 0))
    nodes, fields = [], {}
    keys = {
        "游戏名称":"package-editor-game-title", "应用包名 (applicationId)":"package-editor-application-id",
        "自定义图标":"package-editor-pick-icon", "版本名称":"package-editor-version-name",
        "版本号":"package-editor-version-code", "目标平台":"package-editor-target-platform",
        "打包引擎":"package-editor-engine", "选择游戏文件":"package-editor-pick-source",
        "启动时传感器横屏":"package-editor-auto-landscape", "启用帧率上限":"package-editor-fps-limit",
        "目标帧率":"package-editor-target-fps", "CPU 调度":"package-editor-cpu-affinity",
        "versionName":"package-editor-version-name", "versionCode":"package-editor-version-code",
        "minSdk":"package-editor-min-sdk", "targetSdk":"package-editor-target-sdk",
        "60 FPS":"package-editor-target-fps", "系统调度":"package-editor-cpu-affinity",
    }
    for node, depth in automation.WalkControl(automation.ControlFromHandle(hwnd)):
        rect = node.BoundingRectangle
        name = node.Name
        if not name or rect.width() <= 0 or rect.height() <= 0:
            continue
        bounds = [rect.left-x, rect.top-y, rect.width(), rect.height()]
        nodes.append({"name":name, "role":node.ControlTypeName, "rect":bounds, "depth":depth})
        key = keys.get(name, name)
        if name == "Android 高级参数" and node.ControlTypeName == "ButtonControl":
            key = "advanced-parameters-trigger"
        if name == "打包游戏编辑" and node.ControlTypeName != "TextControl":
            key = "package-editor-dialog"
        fields.setdefault(key, bounds)
    memory = psutil.Process(win32process.GetWindowThreadProcessId(hwnd)[1]).memory_info()
    info = {"width":width, "height":height, "pixelRatio":ctypes.windll.user32.GetDpiForWindow(hwnd)/96,
            "privateBytes":memory.private, "peakPrivateBytes":memory.peak_pagefile,
            "display":win32api.GetMonitorInfo(win32api.MonitorFromWindow(hwnd))["Device"],
            "opened":opened, "fields":fields, "nodes":nodes}
    target = register(stem+".png")
    capture(hwnd, width, height, target)
    register(stem+".json").write_text(json.dumps(info,ensure_ascii=False,indent=2),encoding="utf-8")
    print(json.dumps({"path":str(target), "display":info["display"], "size":[width,height],
                      "namedNodes":len(nodes), "opened":opened}, ensure_ascii=False))


def activate(app, label, expect, *, navigation=False, hwnd=None):
    candidates = [
        node for node, _ in automation.WalkControl(app)
        if (node.Name == label or node.Name.startswith(label+"，")) and node.ControlTypeName in (
            "TabItemControl", "ListItemControl", "RadioButtonControl", "ButtonControl",
            "MenuItemControl", "HyperlinkControl", "CheckBoxControl",
        )
    ]
    if label == "关闭" and len(candidates) > 1:
        top = win32gui.ClientToScreen(hwnd, (0, 0))[1]
        candidates = [node for node in candidates if node.BoundingRectangle.top >= top]
    if navigation and len(candidates) > 1:
        tabs = [node for node in candidates if node.ControlTypeName == "TabItemControl"]
        if len(tabs) == 1:
            candidates = tabs
    if navigation and len(candidates) > 1:
        # Navigation items belong to one common container with all four destinations.
        labels = {"主页", "工程", "资源", "设置"}
        candidates = [
            node for node in candidates
            if labels <= {s.Name for s, _ in automation.WalkControl(node.GetParentControl())}
        ]
    if len(candidates) != 1:
        matches = [(n.Name, n.ControlTypeName) for n, _ in automation.WalkControl(app)
                   if label in n.Name or n.ControlTypeName == "ButtonControl"]
        raise RuntimeError(f"Ambiguous or missing action {label!r}: {matches}")
    node = candidates[0]
    invoke = node.GetPattern(automation.PatternId.InvokePattern)
    select = node.GetPattern(automation.PatternId.SelectionItemPattern)
    if invoke:
        invoke.Invoke()
    elif select:
        select.Select()
    else:
        raise RuntimeError(f"Cannot activate {label!r} through accessibility")
    target = app.Control(RegexName="^" + re.escape(expect) + "(?:，.*)?$")
    if not target.Exists(12, .1):
        names = [n.Name for n, _ in automation.WalkControl(app) if n.Name][:35]
        raise RuntimeError(f"{label!r} did not reach {expect!r}: {names}")
    ctypes.windll.dwmapi.DwmFlush()


def record_pages(hwnd, app, stage, secondary=False, selected=()):
    def save(name):
        if selected and name not in selected:
            return
        stem = f"mustyou-{name}-{stage}"
        if not (ROOT / "test/longterm" / (stem + ".json")).exists():
            if name == "resources":
                if not app.ButtonControl(Name="加载更多").Exists(18, .2):
                    raise RuntimeError("The catalog did not finish loading")
                # The catalog and the network images become ready at different
                # times. Count only visible card images, not toolbar symbols.
                end = time.monotonic() + 40
                while True:
                    covers = cards = 0
                    for node, _ in automation.WalkControl(app):
                        role = node.ControlTypeName
                        if role not in ("ButtonControl", "ImageControl"):
                            continue
                        bounds = node.BoundingRectangle
                        if bounds.width() <= 0 or bounds.height() <= 0:
                            continue
                        if role == "ImageControl":
                            covers += 1
                        elif node.Name.startswith("打开 ") and node.Name.endswith("的详情"):
                            cards += 1
                    if (cards and covers >= cards) or time.monotonic() >= end:
                        print("Catalog", cards, "visible cards,", covers, "covers", flush=True)
                        break
                    time.sleep(.4)
            if name == "downloads" and not app.Control(Name="还没有下载").Exists(12, .2):
                raise RuntimeError("The isolated download list did not finish loading")
            record(hwnd, stem, True)
    if secondary:
        activate(app, "设置", "完整设置", navigation=True)
        missing = [item for item in CATEGORIES if (not selected or item[2] in selected) and not
                   (ROOT / "test/longterm" / f"mustyou-{item[2]}-{stage}.json").is_file()]
        if missing:
            activate(app, "完整设置", "恢复默认")
            for label, expected, page in missing:
                activate(app, label, expected)
                save(page)
            activate(app, "返回", "完整设置")
        for label, expected, page in SUBPAGES:
            activate(app, label, expected, navigation=label in ("主页", "工程", "资源"), hwnd=hwnd)
            if page:
                save(page)
        if not selected or "ai-config" in selected:
            activate(app, "API 配置", "配置 AI API")
            save("ai-config")
        return
    save("home")
    if not selected or {"projects", "history"}.intersection(selected):
        activate(app, "工程", "可打包游戏", navigation=True)
        save("projects")
        if not selected or "history" in selected:
            activate(app, "打包记录", "暂无打包记录")
            save("history")
            activate(app, "返回", "可打包游戏")
    if not selected or "resources" in selected:
        activate(app, "资源", "重新读取资源库", navigation=True)
        save("resources")
    if not selected or {"settings", "settings-full"}.intersection(selected):
        activate(app, "设置", "完整设置", navigation=True)
        save("settings")
        activate(app, "完整设置", "恢复默认")
        save("settings-full")
        activate(app, "返回", "完整设置")
    activate(app, "主页", "打包游戏", navigation=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--launcher", required=True, type=Path)
    parser.add_argument("--name", required=True)
    parser.add_argument("--only", nargs="+", default=[])
    parser.add_argument("--pages", action="store_true")
    parser.add_argument("--secondary", action="store_true")
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9-]+", args.name):
        parser.error("Use a short lowercase stage name without path separators.")
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    profile = args.work / ("ui-" + uuid.uuid4().hex)
    settings = profile / "GameLauncher/mustyou/appearance.json"
    settings.parent.mkdir(exist_ok=False,parents=True)
    settings.write_text(json.dumps({"dark":False,"follow_system_theme":False,"reduce_motion":True}),encoding="utf-8")
    lock = control("lock", "acquire", "--owner", "Must You Windows package editor", "--ttl", "180", "--timeout", "15")
    token = lock["token"]
    process = None
    hwnd = None
    try:
        control("--lock-token",token,"status","--windows")
        process = subprocess.Popen([str(args.launcher.resolve(strict=True))], cwd=profile,
                                   env=dict(os.environ, APPDATA=str(profile)), creationflags=subprocess.CREATE_NO_WINDOW)
        hwnd = window(process)
        monitors = [win32api.GetMonitorInfo(m[0]) for m in win32api.EnumDisplayMonitors()]
        display = next((m for m in monitors if not (m["Flags"] & 1)), monitors[0])
        left, top, right, bottom = display["Work"]
        x1,y1,x2,y2 = win32gui.GetWindowRect(hwnd)
        win32gui.SetWindowPos(hwnd, 0, left+(right-left-(x2-x1))//2, top+(bottom-top-(y2-y1))//2,
            0, 0, win32con.SWP_NOACTIVATE | win32con.SWP_NOSIZE | win32con.SWP_NOZORDER)
        app = automation.ControlFromHandle(hwnd)
        button = app.ButtonControl(Name="打包游戏")
        if not button.Exists(12, .15):
            record(hwnd, "mustyou-home-"+args.name, False)
            raise RuntimeError("Package button was not present in the Windows accessibility tree")
        if args.secondary:
            record_pages(hwnd, app, args.name, secondary=True, selected=args.only)
            return
        if args.pages:
            record_pages(hwnd, app, args.name, selected=args.only)
            if args.only and "package" not in args.only:
                return
            button = app.ButtonControl(Name="打包游戏")
        button.GetInvokePattern().Invoke()
        opened = app.Control(Name="打包游戏编辑").Exists(12, .15)
        ctypes.windll.dwmapi.DwmFlush()
        record(hwnd, "mustyou-package-"+args.name, opened)
        if not opened:
            raise RuntimeError("The package editor title was not found in the Windows accessibility tree")
    finally:
        try:
            if hwnd and win32gui.IsWindow(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == process.pid:
                win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
        finally:
            control("lock","release","--token",token)


if __name__ == "__main__":
    main()
