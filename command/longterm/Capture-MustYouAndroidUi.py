"""Capture original Android frames and navigate by current accessibility labels."""
import argparse
import io
import json
import re
import subprocess
import sys
import time
from pathlib import Path
import xml.etree.ElementTree as ET
from PIL import Image
import numpy as np
from MustYouUiRoutes import CATEGORIES, EMPTY_DOWNLOADS, EMPTY_HISTORY, SUBPAGES

ROOT = Path(__file__).resolve().parents[2]
ADB = Path("D:/vibecoding/sdk/android/platform-tools/adb.exe")
APP = "org.gamelauncher.mustyou"
WORKSPACE = "D:/vibecoding/command/codexmax.exe"


def invoke(*args):
    return subprocess.run([str(ADB), "-s", options.serial, *args],
                          capture_output=True, check=True, timeout=40).stdout


def evidence(name, data):
    path = ROOT / "test/longterm" / name
    if not path.is_file():
        subprocess.run([WORKSPACE, "workspace", "create", "--root", str(ROOT), "--area", "test",
                        "--lifecycle", "longterm", "--name", name, "--content", "Must You on Android",
                        "--confirm"], check=True, stdout=subprocess.DEVNULL)
    path.write_bytes(data)


def label(node):
    return node.get("content-desc") or node.get("text") or ""


def matches(node, name):
    title = label(node)
    return title == name or title.startswith((name + "，", name + "\n"))


def describe(tree):
    return [(label(n)[:24], n.get("bounds")) for n in tree.iter("node") if label(n)
            and n.get("package") not in ("com.android.systemui", "com.google.android.inputmethod.latin")]


def snapshot(expect="", *, selected=False):
    stop = time.monotonic() + 18
    while True:
        destination = "/data/local/tmp/mustyou-qa-hierarchy.xml"
        command = ["uiautomator", "dump", destination]
        if options.uiautomator32:
            # MuMu Android 15's 64-bit dump process crashes during shutdown.
            # Use the system's other launcher for the same UI Automator JAR.
            command = [
                "CLASSPATH=/system/framework/android.test.runner.jar:/system/framework/uiautomator.jar",
                "app_process32", "/system/bin", "com.android.commands.uiautomator.Launcher",
                "dump", destination,
            ]
        result = subprocess.run([str(ADB), "-s", options.serial, "shell", *command],
                                capture_output=True, timeout=40)
        status = result.stdout + result.stderr
        if (not status.strip() or b"null root node" in status.lower()
                or b"could not get idle state" in status.lower()) and time.monotonic() < stop:
            continue
        result.check_returncode()
        if b"dumped to:" not in status:
            raise RuntimeError(status.decode("utf-8", errors="replace") or "No active Android window")
        raw = invoke("exec-out", "cat", destination)
        if b"</hierarchy>" in raw:
            tree = ET.fromstring(raw[raw.index(b"<hierarchy"):raw.index(b"</hierarchy>")+12])
            nodes = [n for n in tree.iter("node") if n.get("package") == APP]
            if not nodes:
                raise RuntimeError(f"{APP} is not the foreground application")
            if not expect or any(matches(n, expect) and (not selected or n.get("selected") == "true")
                                 for n in nodes):
                return tree
        if time.monotonic() >= stop:
            detail = describe(tree)[:25] if b"</hierarchy>" in raw else raw[:130]
            raise RuntimeError(f"Missing {expect!r}: {detail}")


def tap(tree, name):
    parent = {child: node for node in tree.iter() for child in node}
    targets = []
    for node in tree.iter("node"):
        if not matches(node, name) or node.get("package") != APP:
            continue
        while node is not None and node.get("clickable") != "true":
            node = parent.get(node)
        if node is None or node.get("enabled") != "true":
            continue
        # Flutter emits the tooltip and its button as two actionable nodes at
        # the same physical rectangle. They represent a single tap target.
        if all(target.get("bounds") != node.get("bounds") for target in targets):
            targets.append(node)
    if len(targets) > 1 and options.index is not None:
        targets = [targets[options.index]]
    if len(targets) > 1 and name == "关闭" and options.flutter:
        # The Flutter dialog and its full-screen barrier share the dismiss label.
        targets = [node for node in targets if node.get("class") == "android.widget.Button"]
    if len(targets) != 1:
        raise RuntimeError(f"Expected one enabled {name!r} control, got {len(targets)}. {describe(tree)[:32]}")
    coords = re.findall(r"-?\d+", targets[0].get("bounds"))
    x0,y0,x1,y1 = map(int, coords)
    invoke("shell", "input", "tap", str((x0+x1)//2), str((y0+y1)//2))


def save(tree, page):
    if not any(node.get("package") == APP for node in tree.iter("node")):
        raise RuntimeError("The launcher is not foreground")
    stem = capture_stem(page)
    data = invoke("exec-out", "screencap", "-p")
    if not data.startswith(b"\x89PNG\r\n\x1a\n"):
        raise RuntimeError("No lossless PNG")
    evidence(stem+".png", data)
    evidence(stem+".xml", ET.tostring(tree, encoding="utf-8", xml_declaration=True))
    print(stem, len(describe(tree)), "named nodes", flush=True)


def capture_stem(page):
    if APP == "org.github.gamelauncher.app":
        return f"flutter-device-{page}-android-{options.stage}"
    return f"mustyou-android-{page}-{options.stage}"


def reach_category(tree, name):
    # The category strip is not exposed as a ScrollView. Its visible tab
    # buttons provide both horizontal swipe endpoints and the common row.
    names = {"画面", *(item[0] for item in CATEGORIES)}
    previous = None
    row_y = None
    def center(node):
        x0,y0,x1,y1 = map(int, re.findall(r"-?\d+", node.get("bounds")))
        return (x0+x1)//2, (y0+y1)//2
    for _ in range(len(names)):
        tabs = [n for n in tree.iter("node") if label(n).split("\n", 1)[0] in names
                and n.get("clickable") == "true" and n.get("package") == APP
                and (n.get("class") == "android.widget.Button" or "个标签" in label(n))]
        if row_y is None:
            selected = next(n for n in tabs if n.get("selected") == "true")
            row_y = center(selected)[1]
        row = [n for n in tabs if center(n)[1] == row_y]
        if any(matches(n, name) for n in row):
            return tree
        bounds = sorted(center(n) for n in row)
        positions = [(label(n), center(n)) for n in row]
        if len(bounds) < 2 or positions == previous:
            raise RuntimeError(f"Cannot reveal {name!r} in {list(map(label, row))}")
        previous = positions
        invoke("shell","input","swipe",*map(str, (*bounds[-1], *bounds[0])), "465")
        tree = snapshot()
    raise RuntimeError(f"Category not reached: {name}")


def reveal_settings_entry(tree, name):
    # Compact standard settings pages scroll vertically. Use the actual list
    # item bounds, leaving the page heading and bottom navigation untouched.
    seen = set()
    while True:
        visible = [(label(n), n.get("bounds")) for n in tree.iter("node")
                   if n.get("package") == APP and n.get("clickable") == "true"]
        if any(matches(n, name) and n.get("clickable") == "true" for n in tree.iter("node")):
            return tree
        state = tuple(visible)
        if state in seen:
            raise RuntimeError(f"Could not reveal {name}: {visible}")
        seen.add(state)
        bounds = [list(map(int, re.findall(r"-?\d+", rect))) for text, rect in visible
                  if text not in ("主页", "工程", "资源", "设置", "返回主页") and rect]
        if len(bounds) < 2:
            raise RuntimeError(f"Settings list unavailable: {visible}")
        x = (bounds[0][0] + bounds[0][2]) // 2
        top, bottom = min(b[1] for b in bounds), max(b[3] for b in bounds)
        invoke("shell", "input", "swipe", str(x), str(bottom-32), str(x), str(top+32), "420")
        tree = snapshot()


def first_run():
    tree = snapshot("首次开始设置")
    save(tree, "setup")
    def reveal(current, target):
        while not any(matches(n, target) and n.get("clickable") == "true"
                      for n in current.iter("node") if n.get("package") == APP):
            areas = [list(map(int, re.findall(r"-?\d+", n.get("bounds"))))
                     for n in current.iter("node") if n.get("package") == APP
                     and n.get("scrollable") == "true"]
            left, top, right, bottom = max(areas, key=lambda rect: rect[3]-rect[1])
            x = str((left+right)//2)
            invoke("shell", "input", "swipe", x, str(bottom-36), x, str(top+46), "420")
            updated = snapshot()
            if describe(updated) == describe(current):
                raise RuntimeError(f"Could not reveal {target}: {describe(current)}")
            current = updated
        return current
    tree = reveal(tree, "清空")
    if not any(matches(n, "已选择 3 / 3") for n in tree.iter("node")):
        raise RuntimeError("Unexpected initial ARM64 selection: " + str(describe(tree)))
    tap(tree, "清空")
    tree = snapshot("已选择 0 / 3")
    tap(tree, "全选")
    tree = snapshot("已选择 3 / 3")
    tree = reveal(tree, "暂不下载")
    save(tree, "setup-selection")
    tap(tree, "暂不下载")
    snapshot("打包游戏")
    print("First-run selection, clear, select all and skip passed", flush=True)


def measure_transition(tree, label_text, destination, route):
    # Record from the same device clock as the trigger. A new adb process
    # per frame misses transitions shorter than one shell round trip.
    nodes = [n for n in tree.iter("node") if n.get("package") == APP and
             n.get("clickable") == "true" and n.get("enabled") == "true"
             and matches(n, label_text)]
    bounds = {n.get("bounds") for n in nodes}
    if len(bounds) != 1:
        raise RuntimeError(f"Ambiguous motion target {label_text}: {describe(tree)}")
    l, t, r, b = map(int, re.findall(r"-?\d+", bounds.pop()))
    x, y = (l+r)//2, (t+b)//2
    script = (
        "date +%s%3N; screencap -p; "
        f"date +%s%3N; input tap {x} {y} & "
        "for i in $(seq 1 18); do date +%s%3N; screencap -p; done; "
        "wait; sleep 0.5; date +%s%3N; screencap -p"
    )
    data = invoke("exec-out", script)
    current = snapshot(destination)
    frames = []
    end = b"IEND\xaeB`\x82"
    for block in data.split(end)[:-1]:
        pos = block.index(b"\x89PNG")
        times = list(map(int, block[:pos].split()))
        if len(times) == 2:
            trigger = times[0]
        raw = block[pos:] + end
        with Image.open(io.BytesIO(raw)) as image:
            rgb = np.array(image.convert("RGB"), dtype=np.int16)
        frames.append((times[-1], raw, rgb))
    old, new = frames[0][2], frames[-1][2]
    def distance(a, b):
        return int(np.abs(a-b).sum())
    whole = distance(old, new)
    points = [[when-trigger, distance(rgb, old), distance(rgb, new)] for when, _, rgb in frames]
    active = [i for i, (_, a, b) in enumerate(points) if min(a, b) > whole * .02]
    if not active:
        raise RuntimeError(f"No transition frame for {route}: {points}")
    middle = min(active, key=lambda i: abs(points[i][1]-points[i][2]))
    stem = capture_stem("motion-" + route)
    for part, index in (("before",0), ("middle",middle), ("end",-1)):
        evidence(stem + "-" + part + ".png", frames[index][1])
    evidence(stem+".json", json.dumps(dict(target=destination, frames=points, middle=middle,
             columns=["msFromTapCommand","rgbDistanceFromStart","rgbDistanceFromEnd"]),
             ensure_ascii=False, indent=2).encode("utf-8"))
    print(stem, "samples", len(points), "selected", points[middle], flush=True)
    return current


def walk():
    def record_page(tree, page):
        stem = ROOT / "test/longterm" / capture_stem(page)
        if not (stem.with_suffix(".xml").exists() and stem.with_suffix(".png").exists()):
            if page == "resources" and APP == "org.gamelauncher.mustyou":
                # The toolbar appears while the catalog is still loading.
                # Wait for the list and cover nodes before taking the one PNG.
                tree = snapshot("加载更多")
                deadline = time.monotonic() + 18
                while time.monotonic() < deadline:
                    visible = [n for n in tree.iter("node") if n.get("package")==APP]
                    images = sum(n.get("class") == "android.widget.ImageView" for n in visible)
                    cards = sum(label(n).startswith("打开 ") and label(n).endswith("的详情") for n in visible)
                    if cards and images >= cards:
                        break
                    tree = snapshot("加载更多")
                print("Catalog", cards, "visible cards,", images, "images", flush=True)
            if page == "downloads" and APP == "org.gamelauncher.mustyou":
                tree = snapshot(EMPTY_DOWNLOADS)
            save(tree, page)
    current = snapshot() if options.secondary else snapshot("打包游戏")
    if options.secondary:
        def has(title):
            return any(matches(node, title) for node in current.iter("node") if node.get("package") == APP)
        if not options.flutter and has("保存") and has("恢复默认"):
            tap(current, "返回")
            current = snapshot("返回主页")
        if options.flutter or not has("返回主页"):
            tap(current, "工程")
            tap(snapshot("可打包游戏"), "设置")
            current = snapshot()
        if options.flutter and not options.shared_pages_only:
            tap(snapshot("完整设置"), "完整设置")
            current = snapshot("恢复默认")
            for name, _, page in CATEGORIES:
                current = reach_category(current, name)
                tap(current, name)
                current = snapshot(name, selected=True)
                record_page(current, page)
            tap(current, "返回")
            current = snapshot("完整设置")
        elif not options.flutter:
            if has("保存") and has("恢复默认"):
                tap(current, "返回")
                current = snapshot("返回主页")
            for name, _, page in CATEGORIES:
                stem = ROOT / "test/longterm" / capture_stem(page)
                if stem.with_suffix(".xml").is_file() and stem.with_suffix(".png").is_file():
                    continue
                tap(reveal_settings_entry(current, name), name)
                current = snapshot("保存")
                if not has(name):
                    raise RuntimeError(f"Expected the {name} detail header")
                record_page(current, page)
                tap(current, "返回")
                current = snapshot("返回主页")
            current = reveal_settings_entry(current, "资源搜索")
        for name, expected, page in SUBPAGES:
            if not options.flutter and name in ("资源搜索", "引擎与外置应用状态"):
                current = reveal_settings_entry(current, name)
            tap(current, name)
            current = snapshot("资源搜索" if expected == "完整设置" and not options.flutter else expected)
            if page:
                record_page(current, page)
        tap(current, "API 配置")
        record_page(snapshot("配置 AI API"), "ai-config")
        return
    record_page(current, "home")
    for action, expected, page in [
        ("打包游戏", "打包游戏编辑", "package"),
        ("取消", "打包游戏", ""),
        ("工程", "可打包游戏", "projects"),
        ("打包记录", EMPTY_HISTORY, "history"),
        ("返回", "可打包游戏", ""),
        ("资源", "重新读取资源库", "resources"),
        ("设置", "完整设置" if options.flutter else "外观", "settings"),
        ("完整设置" if options.flutter else "画面", "恢复默认", "settings-full"),
    ]:
        if options.shared_pages_only and page == "settings":
            return
        tap(current, action)
        current = snapshot(expected)
        if page:
            record_page(current, page)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--serial", required=True)
    parser.add_argument("--uiautomator32", action="store_true")
    parser.add_argument("--stage", required=True)
    parser.add_argument("--pages", action="store_true")
    parser.add_argument("--first-run", action="store_true")
    parser.add_argument("--motion", action="store_true")
    parser.add_argument("--secondary", action="store_true")
    parser.add_argument("--flutter", action="store_true")
    parser.add_argument("--shared-pages-only", action="store_true")
    parser.add_argument("--tap")
    parser.add_argument("--index", type=int)
    parser.add_argument("--expect", default="")
    parser.add_argument("--save")
    options = parser.parse_args()
    if invoke("get-state").strip() != b"device":
        sys.exit("The selected Android device is not ready.")
    if not re.fullmatch("[a-z0-9-]+", options.stage + (options.save or "")):
        sys.exit("Invalid capture name")
    if options.flutter:
        APP = "org.github.gamelauncher.app"
    if options.motion:
        projects = measure_transition(snapshot("打包游戏"), "工程", "可打包游戏", "navigation")
        measure_transition(projects, "打包记录", EMPTY_HISTORY, "history")
    elif options.first_run:
        first_run()
    elif options.pages or options.secondary:
        walk()
    else:
        if options.tap:
            tap(snapshot(), options.tap)
        latest = snapshot(options.expect)
        if options.save:
            save(latest, options.save)
        print(describe(latest)[:32])
