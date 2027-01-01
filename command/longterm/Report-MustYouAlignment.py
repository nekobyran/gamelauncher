"""Compare matched launcher routes on native grids and present the original PNGs."""
import argparse
import importlib.util
import json
from pathlib import Path
import re
import subprocess
from types import SimpleNamespace

from MustYouUiRoutes import CATEGORIES
from MustYouAlignmentTemplate import SETTINGS_TEMPLATE, TEMPLATE

ROOT = Path(__file__).resolve().parents[2]
EVIDENCE = ROOT / "test/longterm"
SPEC = importlib.util.spec_from_file_location("measure", Path(__file__).with_name("Measure-MustYouPackageUi.py"))
MEASURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MEASURE)

PAGES = {
    "package":"打包游戏编辑", "home":"主页", "projects":"工程", "history":"打包记录",
    "settings":"设置", "settings-full":"设置 · 画面", "resources":"资源",
    **{page:"设置 · " + title for title, _, page in CATEGORIES},
    "resource-settings":"资源搜索设置", "engine-status":"引擎与外置应用",
    "compatibility":"兼容性测试中心", "downloads":"下载管理", "ai-workbench":"AI 工作台",
    "ai-config":"配置 AI API",
}


def save(name, data):
    path = EVIDENCE / name
    if not path.is_file():
        subprocess.run(["D:/vibecoding/command/codexmax.exe","workspace","create","--root",str(ROOT),
                        "--area","test","--lifecycle","longterm","--name",name,
                        "--content","Must You UI evidence","--confirm"], check=True, stdout=subprocess.DEVNULL)
    path.write_text(data, encoding="utf-8", newline="\n")


def page_record(platform, stage, page, device, *, loaded_catalog=False, android_reference=None):
    mobile = platform == "android"
    after = "mustyou-" + ("android-" if mobile else "") + page + "-" + stage
    before = "flutter-" + ("editor-route" if page == "package" else page) + "-" + platform
    if device:
        before = "flutter-device-" + page + "-" + platform
        probe = EVIDENCE / "flutter-live-probe-windows.json"
        if not mobile and page in {"resources", "downloads", "engine-status", "ai-config"} and probe.is_file() and probe.stat().st_size > 32:
            if json.loads(probe.read_bytes()).get("testSucceeded"):
                before = "flutter-live-" + page + "-windows"
    if loaded_catalog:
        before = "flutter-catalog149-resources-windows"
    if mobile and device and android_reference:
        before += "-" + android_reference
    arg = SimpleNamespace(reference=EVIDENCE/(before+".png"), actual=EVIDENCE/(after+".png"),
                          geometry=EVIDENCE/(before+(".xml" if device and mobile else ".json")),
                          native_geometry=EVIDENCE/(after+(".xml" if mobile else ".json")))
    if not all(f.is_file() and f.stat().st_size > 32 for f in vars(arg).values()):
        return None
    name = after + ("-device-diff.json" if device else "-diff.json")
    if loaded_catalog:
        name = after + "-loaded-diff.json"
    if mobile and device and android_reference:
        name = after + "-" + android_reference + "-diff.json"
    output = EVIDENCE / name
    data = None
    if output.is_file() and output.stat().st_size > 32 and all(
            f.stat().st_mtime_ns <= output.stat().st_mtime_ns for f in [*vars(arg).values(), Path(MEASURE.__file__)]):
        data = json.loads(output.read_text(encoding="utf-8-sig"))
    if data is None or data["reference"] != arg.reference.name:
        data = MEASURE.measure(arg)
        save(name, json.dumps(data, ensure_ascii=False, indent=2))
    if data["reference"] != arg.reference.name or data["actual"] != arg.actual.name:
        raise ValueError("Evidence name already belongs to another reference: " + name)
    stats = data["wholeClient"]
    controls = data.get("pairedControls")
    if controls:
        # UI Automation can expose integer rectangles even when Flutter
        # laid a control out on fractional logical pixels. Report both, and
        # keep the exact figure as the acceptance criterion.
        distance = []
        rounded = 0
        for key, delta in controls["deltaXYWH"].items():
            distance.extend(abs(value) for value in delta)
            pair = data["regions"][key]
            ref, new = pair["referenceBounds"], pair["nativeBounds"]
            if all(round(a) == round(b) for a, b in zip(ref, new, strict=True)):
                rounded += 1
        controls["rounded"] = rounded
        controls["maxDeviation"] = max(distance, default=0.0)
    print(f"{platform}/{stage}/{page} {stats['exactPercent']}% {stats['differentBytes']} bytes",
          f"{controls['identical']}/{controls['count']} bounds" if controls else "", flush=True)
    return dict(platform=platform, stage=stage, page=page, label=PAGES[page], device=device, file=name,
                controls=controls, **{k:data[k] for k in ("reference","actual","width","height","wholeClient")})


def settings_record(targets, android_reference=None, windows_reference=None, chrome_stage=None,
                    android_motion_stage=None):
    if chrome_stage:
        targets = ["windows/" + chrome_stage, *targets]
    categories = [("设置入口", "settings"), ("画面", "settings-full")]
    categories.extend((title, page) for title, _, page in CATEGORIES)
    screens = []
    motion = {}
    for title, page in categories:
        captures = {}
        for target in targets:
            platform, stage = target.split("/")
            mobile = platform == "android"
            stem = "mustyou-" + ("android-" if mobile else "") + page + "-" + stage
            image = EVIDENCE / (stem + ".png")
            tree = EVIDENCE / (stem + (".xml" if mobile else ".json"))
            if platform not in captures and image.is_file() and tree.is_file():
                captures[platform] = {"image": image.name, "tree": tree.name}
        screens.append({"title": title, "captures": captures})
    for target in targets:
        platform, stage = target.split("/")
        if platform != "windows":
            continue
        for name in ("navigation", "settings"):
            stem = f"mustyou-{name}-fade-{stage}"
            record = EVIDENCE / (stem + ".json")
            if name in motion or not record.is_file():
                continue
            sample = json.loads(record.read_bytes())
            motion[name] = dict(stem=stem, frame=sample["frames"][sample["middle"]])
    setup = {}
    captures = list(targets)
    if android_motion_stage:
        captures = [t for t in captures if not t.startswith("android/")]
        captures.append("android/" + android_motion_stage)
    for target in captures:
        platform, stage = target.split("/")
        prefix = "mustyou-" + ("android-" if platform == "android" else "")
        tree = ".xml" if platform == "android" else ".json"
        for page in ("setup", "setup-selection"):
            stem = prefix + page + "-" + stage
            if (EVIDENCE/(stem+".png")).is_file() and (EVIDENCE/(stem+tree)).is_file():
                setup.setdefault(page, {}).setdefault(platform, dict(image=stem+".png", tree=stem+tree))
    for platform, stage in (("android", android_reference), ("windows", windows_reference)):
        if not stage or platform not in setup.get("setup", {}):
            continue
        reference = EVIDENCE / f"flutter-device-setup-{platform}-{stage}.png"
        capture = setup["setup"][platform]
        left, right = MEASURE.pixels(reference), MEASURE.pixels(EVIDENCE / capture["image"])
        if left.shape != right.shape:
            raise ValueError("First-run references must have the same native dimensions")
        capture.update(reference=reference.name, pixels=MEASURE.compare(left, right))
    windows = []
    if chrome_stage:
        for page, title in PAGES.items():
            if page in {name for _, name in categories}:
                continue
            stem = f"mustyou-{page}-{chrome_stage}"
            if not all((EVIDENCE/(stem+ext)).is_file() for ext in (".png", ".json")):
                raise ValueError(f"Missing complete window for {page}")
            windows.append(dict(title=title, image=stem+".png", tree=stem+".json"))
    android_motion = []
    for target in captures:
        platform, stage = target.split("/")
        if platform != "android" or not android_reference:
            continue
        for route, title in (("navigation", "主页到工程"), ("history", "工程到打包记录")):
            steps = {}
            for key, stem in (("Flutter", f"flutter-device-motion-{route}-android-{android_reference}"),
                              ("Must You", f"mustyou-android-motion-{route}-{stage}")):
                record = EVIDENCE / (stem + ".json")
                if record.is_file():
                    sample = json.loads(record.read_bytes())
                    steps[key] = dict(stem=stem, count=len(sample["frames"]),
                                      ms=sample["frames"][sample["middle"]][0])
            if len(steps) == 2:
                android_motion.append(dict(title=title, steps=steps))
    return dict(screens=screens, motion=motion, setup=setup, windows=windows, androidMotion=android_motion)


def collect(args):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.version):
        raise ValueError("Expected a three-component application version")
    routes = args.page or list(PAGES)
    if args.standard_settings:
        # The former Flutter tabs are not references for the master-detail layout.
        changed = {"settings", "settings-full", *(page for _, _, page in CATEGORIES)}
        routes = [page for page in routes if page not in changed]
    references = [True] if args.device_only else ([True, False] if args.device else [False])
    rows = []
    for target in args.target:
        if not re.fullmatch(r"(android|windows)/[a-z0-9-]+",target):
            raise ValueError(target)
        platform, stage = target.split("/")
        for page in routes:
            for device in references:
                record = page_record(platform, stage, page, device, android_reference=args.android_reference)
                if record:
                    if device and platform == "windows" and page == "resources":
                        record["loadedCatalog"] = page_record(
                            platform, stage, page, device, loaded_catalog=True,
                        )
                    rows.append(record)
    if not rows:
        raise ValueError("No native pairs ready")
    settings = settings_record(args.target, args.android_reference, args.windows_setup_reference,
                               args.windows_chrome, args.android_motion_stage) if args.standard_settings else None
    if args.report:
        js = json.dumps(rows, ensure_ascii=False).replace("<", r"\u003c")
        html = TEMPLATE.replace("1.3.7", args.version)
        if args.standard_settings:
            settings_html = SETTINGS_TEMPLATE.replace("{{VERSION}}", args.version)
            settings_data = json.dumps(settings, ensure_ascii=False).replace("<", r"\u003c")
            save(f"MustYou-{args.version}-Settings.html",
                 settings_html.replace("/*SETTINGS_EVIDENCE*/", settings_data))
            intro = ""
            if args.windows_chrome:
                intro = ("<p>Windows 的 11 页数值来自接入标题栏前的内容区。最终构建另列带标题栏的实拍，"
                         "没有裁去标题栏或把旧数据当成最终整窗得分。</p>")
            html = html.replace("<!--settings-reference-->", intro + (
                f'<p>标准设置页面 1 已改用分类列表和详情。旧版标签页不再用作这一组的基准。'
                f'<a href="MustYou-{args.version}-Settings.html">查看完整窗口、首次设置、分类和转场</a>。'
                '引擎状态弹窗仍比较整屏，包含下方设置页的改动。</p>'
            ))
        save(f"MustYou-{args.version}-UI.html", html.replace("/*MEASURED_ROUTES*/", js))
    if args.summary:
        summary = {
            "version":args.version,
            "method":"整张原生截图按 RGBA8 比较。每个像素的四个通道都相同才计入相同像素。未排除时钟、动态内容或联网封面。",
            "bounds":"可配对的控件按左、上、宽、高四项严格比较。保留平台返回的小数像素差，控件数不代表未配对的元素。",
            "roundedBounds":"另列两端的左、上、宽、高分别取最近整数后相同的数量。恰为半像素时取偶数。取整结果不计入严格相同数量。",
            "scope":"每一页取同平台最近一次采集。原版来自 Flutter 设备界面，不混入组件测试画面。版本变更时只补拍受影响的界面。",
            "platforms":{},
        }
        if args.standard_settings:
            summary["standardSettings"] = settings
            summary["scope"] = (
                "使用 Flutter 原生窗口与设备截图逐页比较。标准设置页面 1 另行记录，不沿用原版标签页作为基准。"
                "引擎状态弹窗比较整张图，背景包含设置页改动。"
            )
            if args.windows_chrome:
                summary["scope"] += "Windows 11 页使用接入标题栏前的内容区，最终整窗在 standardSettings.windows 单列。"
        for platform in ("android","windows"):
            latest = {}
            for row in rows:
                if row["device"] and row["platform"] == platform:
                    latest.setdefault(row["page"],row)
            if set(latest) != set(routes):
                raise ValueError(f"Incomplete {platform} routes for publication")
            pages = []
            for page in routes:
                row = latest[page]
                controls = row["controls"]
                pages.append(dict(
                    id=page, name=row["label"], capture=row["stage"],
                    dimensions=[row["width"],row["height"]],
                    reference=row["reference"], actual=row["actual"],
                    pixels=row["wholeClient"],
                    controls={"paired":controls["count"], "equal":controls["identical"],
                              "rounded":controls["rounded"], "maxDeviationPx":controls["maxDeviation"]},
                ))
                if row.get("loadedCatalog"):
                    pages[-1]["loadedCatalog"] = row["loadedCatalog"]
            n = sum(p["pixels"]["pixels"] for p in pages)
            exact = sum(p["pixels"]["exactPixels"] for p in pages)
            summary["platforms"][platform] = dict(
                pages=len(pages), matchedPages=sum(p["pixels"]["differentBytes"] == 0 for p in pages),
                exactPercent=round(100*exact/n,5), pixels=n, exactPixels=exact,
                differentBytes=sum(p["pixels"]["differentBytes"] for p in pages),
                equalControls=sum(p["controls"]["equal"] for p in pages),
                roundedControls=sum(p["controls"]["rounded"] for p in pages),
                maxControlDeviationPx=max(p["controls"]["maxDeviationPx"] for p in pages),
                pairedControls=sum(p["controls"]["paired"] for p in pages), results=pages,
            )
        save(f"mustyou-alignment-v{args.version}.json", json.dumps(summary, ensure_ascii=False, indent=2)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", action="append", required=True)
    parser.add_argument("--version", default="1.3.7")
    parser.add_argument("--device", action="store_true")
    parser.add_argument("--device-only", action="store_true")
    parser.add_argument("--android-reference", type=lambda s: re.fullmatch("[a-z0-9-]+", s)[0])
    parser.add_argument("--windows-setup-reference", type=lambda s: re.fullmatch("[a-z0-9-]+", s)[0])
    parser.add_argument("--windows-chrome", type=lambda s: re.fullmatch("[a-z0-9-]+", s)[0])
    parser.add_argument("--android-motion-stage", type=lambda s: re.fullmatch("[a-z0-9-]+", s)[0])
    parser.add_argument("--standard-settings", action="store_true")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--summary", action="store_true")
    parser.add_argument("--page", choices=list(PAGES), action="append")
    collect(parser.parse_args())
