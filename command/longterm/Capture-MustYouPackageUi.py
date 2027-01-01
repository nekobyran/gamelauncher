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
from MustYouUiRoutes import CATEGORIES, EMPTY_DOWNLOADS, EMPTY_HISTORY, SUBPAGES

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


def capture(hwnd, width, height, path, *, raw_client=False):
    dc = win32gui.GetWindowDC(hwnd)
    src = win32ui.CreateDCFromHandle(dc)
    dest = src.CreateCompatibleDC()
    bmp = win32ui.CreateBitmap()
    try:
        bmp.CreateCompatibleBitmap(src, width, height)
        previous = dest.SelectObject(bmp)
        print_window = ctypes.windll.user32.PrintWindow
        print_window.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]
        # PW_RENDERFULLCONTENT requests the compositor's scaled image. For
        # one-to-one comparisons take the client bitmap before DPI scaling.
        if not print_window(hwnd, dest.GetSafeHdc(), 1 if raw_client else 3):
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


def record(hwnd, stem, opened, *, raw_client=False):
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
    capture(hwnd, width, height, target, raw_client=raw_client)
    register(stem+".json").write_text(json.dumps(info,ensure_ascii=False,indent=2),encoding="utf-8")
    print(json.dumps({"path":str(target), "display":info["display"], "size":[width,height],
                      "namedNodes":len(nodes), "opened":opened}, ensure_ascii=False))


def activate(app, label, expect, *, navigation=False, hwnd=None):
    candidates = [
        node for node, _ in automation.WalkControl(app)
        if (node.Name == label or node.Name.startswith((label+"，", label+"\n"))) and node.ControlTypeName in (
            "TabItemControl", "ListItemControl", "RadioButtonControl", "ButtonControl",
            "MenuItemControl", "HyperlinkControl", "CheckBoxControl",
        )
    ]
    if label == "关闭":
        top = win32gui.ClientToScreen(hwnd, (0, 0))[1]
        candidates = [node for node in candidates if node.BoundingRectangle.top >= top + 32]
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
    target = app.Control(RegexName="^" + re.escape(expect) + r"(?:[，\n][\s\S]*)?$")
    if not target.Exists(12, .1):
        names = [n.Name for n, _ in automation.WalkControl(app) if n.Name][:35]
        raise RuntimeError(f"{label!r} did not reach {expect!r}: {names}")
    ctypes.windll.dwmapi.DwmFlush()


def record_pages(hwnd, app, stage, secondary=False, selected=(), *, raw_client=False):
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
            if name == "downloads" and not app.Control(Name=EMPTY_DOWNLOADS).Exists(12, .2):
                raise RuntimeError("The isolated download list did not finish loading")
            record(hwnd, stem, True, raw_client=raw_client)
    if secondary:
        activate(app, "设置", "跟随系统主题", navigation=True)
        missing = [item for item in CATEGORIES if (not selected or item[2] in selected) and not
                   (ROOT / "test/longterm" / f"mustyou-{item[2]}-{stage}.json").is_file()]
        for label, expected, page in missing:
            activate(app, label, expected)
            save(page)
        for label, expected, page in SUBPAGES:
            if expected == "完整设置":
                expected = "资源搜索"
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
            activate(app, "打包记录", EMPTY_HISTORY)
            save("history")
            activate(app, "返回", "可打包游戏")
    if not selected or "resources" in selected:
        activate(app, "资源", "重新读取资源库", navigation=True)
        save("resources")
    if not selected or {"settings", "settings-full"}.intersection(selected):
        activate(app, "设置", "跟随系统主题", navigation=True)
        save("settings")
        if not selected or "settings-full" in selected:
            activate(app, "画面", "自动横屏")
            save("settings-full")
    activate(app, "主页", "打包游戏", navigation=True)


def record_fade(hwnd, app, stage, name, action, expected):
    """Measure a real transition, without enabling any debug renderer."""
    import numpy as np

    width, height = win32gui.GetClientRect(hwnd)[2:]
    rect = action.BoundingRectangle
    x, y = win32gui.ScreenToClient(hwnd, ((rect.left + rect.right)//2, (rect.top + rect.bottom)//2))
    pane_start = rect.right - win32gui.ClientToScreen(hwnd, (0, 0))[0]
    # UI Automation may wait for the application to become idle. Post only to
    # the isolated client so its intermediate frames remain observable.
    point = win32api.MAKELONG(x, y)
    dc = win32gui.GetWindowDC(hwnd)
    src = win32ui.CreateDCFromHandle(dc)
    dest = src.CreateCompatibleDC()
    bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(src, width, height)
    previous = dest.SelectObject(bmp)
    paint = ctypes.windll.user32.PrintWindow
    paint.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]

    def frame():
        if not paint(hwnd, dest.GetSafeHdc(), 1):
            raise RuntimeError("No client frame during transition")
        return bmp.GetBitmapBits(True)

    try:
        before = frame()
        samples = []
        start = time.perf_counter()
        win32gui.PostMessage(hwnd, win32con.WM_MOUSEMOVE, 0, point)
        win32gui.PostMessage(hwnd, win32con.WM_LBUTTONDOWN, win32con.MK_LBUTTON, point)
        win32gui.PostMessage(hwnd, win32con.WM_LBUTTONUP, 0, point)
        while time.perf_counter() - start < .65:
            pixels = frame()
            samples.append((round(1000 * (time.perf_counter() - start)), pixels))
            time.sleep(.016)
        if not app.Control(Name=expected).Exists(5, .1):
            raise RuntimeError(f"Expected {expected!r} after {name}")
        final = frame()
    finally:
        dest.SelectObject(previous)
        win32gui.DeleteObject(bmp.GetHandle())
        dest.DeleteDC()
        src.DeleteDC()
        win32gui.ReleaseDC(hwnd, dc)

    # These are contrast measurements, not pixel-equality scores. Select
    # pixels that have the common surface color at just one endpoint.
    def rgb(data):
        return np.frombuffer(data, dtype=np.uint8).reshape(height, width, 4)[:, pane_start:, 2::-1]

    old, new = rgb(before), rgb(final)
    background = np.median(old[np.all(old == new, axis=2)], axis=0).astype(np.int16)
    was = np.all(old == background, axis=2)
    now = np.all(new == background, axis=2)
    outgoing = now & ~was
    incoming = was & ~now

    def contrast(data, mask):
        return int(np.abs(data[mask] - background).sum())

    old_total = contrast(old, outgoing)
    new_total = contrast(new, incoming)
    if not old_total or not new_total:
        raise RuntimeError(f"No independent old and new content in {name}")
    levels = []
    for elapsed, raw in samples:
        shot = rgb(raw)
        levels.append([elapsed, round(contrast(shot, outgoing) / old_total, 4),
                       round(contrast(shot, incoming) / new_total, 4)])
    middle = min(range(len(levels)), key=lambda i: abs(levels[i][1] - levels[i][2]))
    stem = f"mustyou-{name}-fade-{stage}"
    for label, frame_data in (("before", before), ("middle", samples[middle][1]), ("end", final)):
        path = register(f"{stem}-{label}.png")
        Image.frombuffer("RGB", (width, height), frame_data, "raw", "BGRX", 0, 1).save(path, format="PNG")
    motion = dict(name=name, width=width, height=height, paneStart=pane_start, background=background.tolist(),
                  columns=["relativeMs", "oldContrast", "newContrast"], frames=levels, middle=middle)
    register(stem + ".json").write_text(json.dumps(motion, indent=2), encoding="utf-8")
    print(stem, levels[middle], "frames", len(levels), flush=True)
    if not any(0 < old_level < 1 and 0 < new_level < 1 for _, old_level, new_level in levels):
        raise RuntimeError(f"Did not observe both pages fading in {name}")


def verify_navigation(hwnd, app, stage):
    record_fade(hwnd, app, stage, "navigation", app.TabItemControl(Name="工程"), "可打包游戏")
    activate(app, "设置", "跟随系统主题", navigation=True)
    time.sleep(.6)
    record_fade(hwnd, app, stage, "settings", app.TabItemControl(Name="性能"), "帧率限制")
    app.EditControl(Name="搜索设置").GetValuePattern().SetValue("翻译")
    if not app.ButtonControl(Name="清空搜索").Exists(4) or not app.TabItemControl(Name="屏幕翻译").Exists(2):
        raise RuntimeError("Translation settings not found through search")
    if app.TabItemControl(Name="触屏").Exists(.1):
        raise RuntimeError("Search did not filter the category list")
    activate(app, "清空搜索", "触屏")
    activate(app, "PC 引擎", "打开 PC 引擎设置")
    activate(app, "打开 PC 引擎设置", "PC 引擎设置")
    activate(app, "返回", "打开 PC 引擎设置")
    activate(app, "返回主页", "打包游戏")
    print("Search, clear, PC engine, return and home passed", flush=True)


def first_run(hwnd, app, args, settings):
    title = app.Control(Name="首次开始设置")
    if not title.Exists(8, .1):
        raise RuntimeError("The new profile did not show first-run component selection")
    record(hwnd, "mustyou-setup-"+args.name, True, raw_client=args.reference_client)
    def reveal(label):
        target = app.ButtonControl(Name=label)
        width, height = win32gui.GetClientRect(hwnd)[2:]
        point = win32gui.ClientToScreen(hwnd, (width//2, height//2))
        location = (point[0] & 65535) | ((point[1] & 65535) << 16)
        for _ in range(12):
            if target.Exists(.1):
                rect = target.BoundingRectangle
                if rect.height() > 12 and rect.width() > 0:
                    return target
            win32gui.PostMessage(hwnd, win32con.WM_MOUSEWHEEL, (-240 & 65535) << 16, location)
            time.sleep(.22)
        raise RuntimeError("Could not reveal " + label)
    reveal("清空").GetInvokePattern().Invoke()
    if not app.Control(RegexName=r"^已选择 0 / [1-9]").Exists(3):
        raise RuntimeError("Clear did not reset selected components")
    reveal("全选").GetInvokePattern().Invoke()
    if not app.Control(RegexName=r"^已选择 ([1-9]\d*) / \1$").Exists(3):
        raise RuntimeError("Select all did not select every available component")
    skip = reveal("暂不下载")
    record(hwnd, "mustyou-setup-selection-"+args.name, True, raw_client=args.reference_client)
    skip.GetInvokePattern().Invoke()
    if not app.ButtonControl(Name="打包游戏").Exists(8):
        raise RuntimeError("Skipping first-run downloads did not reach home")
    marker = settings.with_name("gamelaucher_runtime_download_onboarding_v1")
    if json.loads(marker.read_bytes()) is not True:
        raise RuntimeError("First-run decision was not persisted")
    print("First-run selection, clear, select all and skip passed", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--motion", action="store_true",
                        help="Record navigation and settings fades, then exercise settings search and return")
    parser.add_argument("--reference-client", action="store_true",
                        help="Capture the 1280 x 820 client at 96 dpi without compositor scaling")
    parser.add_argument("--launcher", required=True, type=Path)
    parser.add_argument("--name", required=True)
    parser.add_argument("--only", nargs="+", default=[])
    parser.add_argument("--pages", action="store_true")
    parser.add_argument("--first-run", action="store_true")
    parser.add_argument("--flutter-first-run", action="store_true")
    parser.add_argument("--system-theme", action="store_true")
    parser.add_argument("--secondary", action="store_true")
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9-]+", args.name):
        parser.error("Use a short lowercase stage name without path separators.")
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    profile = args.work / ("ui-" + uuid.uuid4().hex)
    settings = profile / "GameLauncher/mustyou/appearance.json"
    settings.parent.mkdir(exist_ok=False,parents=True)
    appearance = {"dark": False, "follow_system_theme": args.first_run or args.system_theme, "reduce_motion": not args.motion}
    if args.motion:
        appearance["page_switch_animation_style"] = "fade"
        appearance["top_route_animation_style"] = "fade"
    settings.write_text(json.dumps(appearance), encoding="utf-8")
    if not (args.first_run or args.flutter_first_run):
        settings.with_name("gamelaucher_runtime_download_onboarding_v1").write_text("true", encoding="utf-8")
    lock = control("lock", "acquire", "--owner", "Must You Windows package editor", "--ttl", "300", "--timeout", "600")
    token = lock["token"]
    process = None
    hwnd = None
    try:
        control("--lock-token",token,"status","--windows")
        environment = dict(os.environ, APPDATA=str(profile), LOCALAPPDATA=str(profile / "Local"))
        if args.reference_client:
            environment["__COMPAT_LAYER"] = "DPIUNAWARE"
        process = subprocess.Popen([str(args.launcher.resolve(strict=True))], cwd=profile,
                                   env=environment, creationflags=subprocess.CREATE_NO_WINDOW)
        hwnd = window(process)
        monitors = [win32api.GetMonitorInfo(m[0]) for m in win32api.EnumDisplayMonitors()]
        display = next((m for m in monitors if not (m["Flags"] & 1)), monitors[0])
        left, top, right, bottom = display["Work"]
        x1,y1,x2,y2 = win32gui.GetWindowRect(hwnd)
        win32gui.SetWindowPos(hwnd, 0, left+(right-left-(x2-x1))//2, top+(bottom-top-(y2-y1))//2,
            0, 0, win32con.SWP_NOACTIVATE | win32con.SWP_NOSIZE | win32con.SWP_NOZORDER)
        if args.reference_client:
            # Use the same coordinate space as the unscaled client bitmap.
            # On a 150% desktop, resizing in physical pixels can lose one pixel.
            user32 = ctypes.windll.user32
            user32.GetWindowDpiAwarenessContext.restype = ctypes.c_void_p
            user32.SetThreadDpiAwarenessContext.argtypes = [ctypes.c_void_p]
            user32.SetThreadDpiAwarenessContext(user32.GetWindowDpiAwarenessContext(hwnd))
            _, _, width, height = win32gui.GetClientRect(hwnd)
            if (width, height) != (1280, 820):
                outer = win32gui.GetWindowRect(hwnd)
                win32gui.SetWindowPos(
                    hwnd, 0, 0, 0, outer[2] - outer[0] - width + 1280,
                    outer[3] - outer[1] - height + 820,
                    win32con.SWP_NOMOVE | win32con.SWP_NOACTIVATE | win32con.SWP_NOZORDER,
                )
                ctypes.windll.dwmapi.DwmFlush()
            size = win32gui.GetClientRect(hwnd)[2:]
            dpi = user32.GetDpiForWindow(hwnd)
            print("Reference client", size, "DPI", dpi, "initial", (width, height), flush=True)
            if size != (1280, 820) or dpi != 96:
                raise RuntimeError(f"Expected 1280 x 820 at 96 DPI, got {size} at {dpi} DPI")
        if args.flutter_first_run:
            time.sleep(2)
            record(hwnd, "flutter-device-setup-windows-"+args.name, True, raw_client=args.reference_client)
            return
        app = automation.ControlFromHandle(hwnd)
        if args.first_run:
            first_run(hwnd, app, args, settings)
            if not (args.motion or args.pages or args.secondary):
                return
        button = app.ButtonControl(Name="打包游戏")
        if not button.Exists(12, .15):
            record(hwnd, "mustyou-home-"+args.name, False, raw_client=args.reference_client)
            raise RuntimeError("Package button was not present in the Windows accessibility tree")
        if args.motion:
            ctypes.windll.dwmapi.DwmFlush()
            verify_navigation(hwnd, app, args.name)
            return
        if args.secondary:
            record_pages(hwnd, app, args.name, secondary=True, selected=args.only, raw_client=args.reference_client)
            return
        if args.pages:
            record_pages(hwnd, app, args.name, selected=args.only, raw_client=args.reference_client)
            if args.only and "package" not in args.only:
                return
            button = app.ButtonControl(Name="打包游戏")
        button.GetInvokePattern().Invoke()
        opened = app.Control(Name="打包游戏编辑").Exists(12, .15)
        ctypes.windll.dwmapi.DwmFlush()
        record(hwnd, "mustyou-package-"+args.name, opened, raw_client=args.reference_client)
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
