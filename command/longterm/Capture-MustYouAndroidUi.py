"""Capture original Android frames and navigate by current accessibility labels."""
import argparse
import re
import subprocess
import sys
import time
from pathlib import Path
import xml.etree.ElementTree as ET
from MustYouUiRoutes import CATEGORIES, SUBPAGES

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
        result = subprocess.run([str(ADB), "-s", options.serial, "shell", "uiautomator",
                                 "dump", destination], capture_output=True, timeout=40)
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
            if not expect or any(matches(n, expect) and (not selected or n.get("selected") == "true")
                                 for n in tree.iter("node")):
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
        return f"flutter-device-{page}-android"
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
                tree = snapshot("还没有下载")
            save(tree, page)
    current = snapshot("打包游戏")
    if options.secondary:
        tap(current, "工程")
        tap(snapshot("可打包游戏"), "设置")
        if options.flutter:
            tap(snapshot("完整设置"), "完整设置")
            current = snapshot("恢复默认")
            for name, _, page in CATEGORIES:
                current = reach_category(current, name)
                tap(current, name)
                current = snapshot(name, selected=True)
                record_page(current, page)
            tap(current, "返回")
            current = snapshot("完整设置")
        else:
            current = snapshot("外观")
            for name, _, page in CATEGORIES:
                tap(reveal_settings_entry(current, name), name)
                current = snapshot("保存")
                record_page(current, page)
                tap(current, "返回")
                current = snapshot()
            current = reveal_settings_entry(current, "资源搜索")
        for name, expected, page in SUBPAGES:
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
        ("打包记录", "打包记录为空" if APP == "org.github.gamelauncher.app" else "暂无打包记录", "history"),
        ("返回", "可打包游戏", ""),
        ("资源", "重新读取资源库", "resources"),
        ("设置", "完整设置" if options.flutter else "外观", "settings"),
        ("完整设置" if options.flutter else "画面", "恢复默认", "settings-full"),
    ]:
        tap(current, action)
        current = snapshot(expected)
        if page:
            record_page(current, page)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--serial", required=True)
    parser.add_argument("--stage", required=True)
    parser.add_argument("--pages", action="store_true")
    parser.add_argument("--secondary", action="store_true")
    parser.add_argument("--flutter", action="store_true")
    parser.add_argument("--tap")
    parser.add_argument("--index", type=int)
    parser.add_argument("--expect", default="")
    parser.add_argument("--save")
    options = parser.parse_args()
    if not re.fullmatch(r"emulator-\d+", options.serial):
        sys.exit("Use a dedicated emulator for the launcher capture.")
    if not re.fullmatch("[a-z0-9-]+", options.stage + (options.save or "")):
        sys.exit("Invalid capture name")
    if options.flutter:
        APP = "org.github.gamelauncher.app"
    if options.pages or options.secondary:
        walk()
    else:
        if options.tap:
            tap(snapshot(), options.tap)
        latest = snapshot(options.expect)
        if options.save:
            save(latest, options.save)
        print(describe(latest)[:32])
