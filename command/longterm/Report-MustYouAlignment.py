"""Compare matched launcher routes on native grids and present the original PNGs."""
import argparse
import importlib.util
import json
from pathlib import Path
import re
import subprocess
from types import SimpleNamespace

from MustYouUiRoutes import CATEGORIES
from MustYouAlignmentTemplate import TEMPLATE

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


def page_record(platform, stage, page, device):
    mobile = platform == "android"
    after = "mustyou-" + ("android-" if mobile else "") + page + "-" + stage
    before = "flutter-" + ("editor-route" if page == "package" else page) + "-" + platform
    if device:
        before = "flutter-device-" + page + "-" + platform
        probe = EVIDENCE / "flutter-live-probe-windows.json"
        if not mobile and page in {"resources", "downloads", "engine-status", "ai-config"} and probe.is_file() and probe.stat().st_size > 32:
            if json.loads(probe.read_bytes()).get("testSucceeded"):
                before = "flutter-live-" + page + "-windows"
    arg = SimpleNamespace(reference=EVIDENCE/(before+".png"), actual=EVIDENCE/(after+".png"),
                          geometry=EVIDENCE/(before+(".xml" if device and mobile else ".json")),
                          native_geometry=EVIDENCE/(after+(".xml" if mobile else ".json")))
    if not all(f.is_file() and f.stat().st_size > 32 for f in vars(arg).values()):
        return None
    name = after + ("-device-diff.json" if device else "-diff.json")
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


def collect(args):
    rows = []
    for target in args.target:
        if not re.fullmatch(r"(android|windows)/[a-z0-9-]+",target):
            raise ValueError(target)
        platform, stage = target.split("/")
        for page in args.page or PAGES:
            for device in ([True, False] if args.device else [False]):
                record = page_record(platform, stage, page, device)
                if record:
                    rows.append(record)
    if not rows:
        raise ValueError("No native pairs ready")
    if args.report:
        js = json.dumps(rows, ensure_ascii=False).replace("<", r"\u003c")
        save("MustYou-1.3.7-UI.html", TEMPLATE.replace("/*MEASURED_ROUTES*/", js))
    if args.summary:
        summary = {
            "version":"1.3.7",
            "method":"整张原生截图按 RGBA8 比较。每个像素的四个通道都相同才计入相同像素。未排除时钟、动态内容或联网封面。",
            "bounds":"可配对的控件按左、上、宽、高四项严格比较。保留平台返回的小数像素差，控件数不代表未配对的元素。",
            "roundedBounds":"另列两端的左、上、宽、高分别取最近整数后相同的数量。恰为半像素时取偶数。取整结果不计入严格相同数量。",
            "scope":"每一页取同平台最近一次采集。原版来自 Flutter 设备界面，不混入组件测试画面。版本变更时只补拍受影响的界面。",
            "platforms":{},
        }
        for platform in ("android","windows"):
            latest = {}
            for row in rows:
                if row["device"] and row["platform"] == platform:
                    latest.setdefault(row["page"],row)
            if set(latest) != set(PAGES):
                raise ValueError(f"Incomplete {platform} routes for publication")
            pages = []
            for page in PAGES:
                row = latest[page]
                controls = row["controls"]
                pages.append(dict(
                    id=page, name=row["label"], capture=row["stage"],
                    dimensions=[row["width"],row["height"]],
                    pixels=row["wholeClient"],
                    controls={"paired":controls["count"], "equal":controls["identical"],
                              "rounded":controls["rounded"], "maxDeviationPx":controls["maxDeviation"]},
                ))
            n = sum(p["pixels"]["pixels"] for p in pages)
            exact = sum(p["pixels"]["exactPixels"] for p in pages)
            summary["platforms"][platform] = dict(
                pages=len(pages), matchedPages=sum(p["pixels"]["differentBytes"] == 0 for p in pages),
                exactPercent=round(100*exact/n,5), pixels=n, exactPixels=exact,
                equalControls=sum(p["controls"]["equal"] for p in pages),
                roundedControls=sum(p["controls"]["rounded"] for p in pages),
                maxControlDeviationPx=max(p["controls"]["maxDeviationPx"] for p in pages),
                pairedControls=sum(p["controls"]["paired"] for p in pages), results=pages,
            )
        save("mustyou-alignment-v1.3.7.json", json.dumps(summary, ensure_ascii=False, indent=2)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", action="append", required=True)
    parser.add_argument("--device", action="store_true")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--summary", action="store_true")
    parser.add_argument("--page", choices=list(PAGES), action="append")
    collect(parser.parse_args())
