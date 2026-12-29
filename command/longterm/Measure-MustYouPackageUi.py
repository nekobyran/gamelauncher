"""Compare two unscaled client screenshots and the Flutter widget bounds."""
import argparse
import json
import re
import xml.etree.ElementTree as ET
from pathlib import Path

import numpy as np
from PIL import Image


def pixels(path):
    with Image.open(path) as image:
        if image.format != "PNG":
            raise ValueError("A native, lossless PNG capture is required")
        return np.asarray(image.convert("RGBA"))


def geometry(path, width, height):
    text = path.read_text(encoding="utf-8-sig")
    if path.suffix.lower() != ".xml":
        return json.loads(text)
    tree = ET.fromstring(text[:text.index("</hierarchy>") + len("</hierarchy>")])
    fields, occurrences, nodes = {}, {}, []
    parents = {child: parent for parent in tree.iter() for child in parent}
    package_editor = any((node.get("content-desc") or node.get("text")) == "打包游戏编辑"
                         for node in tree.iter("node"))
    identity = iter(["package-editor-game-title", "package-editor-application-id"])
    for node in tree.iter("node"):
        if node.get("package") == "com.android.systemui":
            continue
        menu_button = node.get("clickable") == "true" and "快捷菜单" in text
        if menu_button:
            bounds = [int(v) for v in re.findall(r"-?\d+", node.get("bounds", ""))]
            if len(bounds) == 4:
                x0,y0,x1,y1 = bounds
                if y0 == 0 and y1 == height and x0 == 0 and 0 < x1 < width:
                    fields["快捷菜单面板"] = [x1,0,width-x1,height]
                elif y0 == 0 and y1 == height and x1 == width and 0 < x0 < width:
                    fields["快捷菜单面板"] = [0,0,x0,height]
        name = node.get("content-desc") or node.get("text") or node.get("resource-id")
        if package_editor:
            role = node.get("class")
            if role == "android.app.Dialog" and name == "打包游戏编辑":
                name = "package-editor-dialog"
            elif role == "android.widget.EditText":
                name = next(identity, name)
            elif name and name.startswith("Android 高级参数\n"):
                name = "advanced-parameters-trigger"
            elif role == "android.widget.Button":
                name = {"自定义图标":"package-editor-pick-icon",
                        "Android 高级参数":"advanced-parameters-trigger"}.get(name, name)
        if menu_button and not name:
            label = next((part.get("text") for part in node.iter("node") if part.get("text")), None)
            if label:
                name = label + "（点击范围）"
        coords = [int(v) for v in re.findall(r"-?\d+", node.get("bounds", ""))]
        if len(coords) != 4:
            continue
        left, top, right, bottom = coords
        if right <= left or bottom <= top:
            continue
        nodes.append({"name":node.get("content-desc") or node.get("text") or "",
                      "role":node.get("class"), "clickable":node.get("clickable") == "true",
                      "rect":[left, top, right-left, bottom-top]})
        if node.get("class") == "android.widget.SeekBar":
            # Flutter puts the value on the thumb and the title on its
            # surrounding ListTile. RustUI puts the title on the thumb.
            ancestor = node
            while ancestor is not None:
                title = ancestor.get("text") or ancestor.get("content-desc") or ""
                if title and not re.fullmatch(r"[\d.]+%?", title):
                    nodes[-1]["sliderTitle"] = title.splitlines()[0]
                    break
                ancestor = parents.get(ancestor)
        if not name:
            continue
        occurrences[name] = occurrences.get(name, 0) + 1
        key = name if occurrences[name] == 1 else f"{name} #{occurrences[name]}"
        fields[key] = [left, top, right-left, bottom-top]
    record = {"width":width, "height":height, "pixelRatio":1, "fields":fields, "nodes":nodes}
    if path.name.startswith("flutter-device-") and path.name.endswith("-android.xml"):
        page = path.name[len("flutter-device-"):-len("-android.xml")]
        record["page"] = page
        fields.update(control_keys(page,record))
    return record


def control_keys(page, native):
    """Match the Flutter widget key to its native control, never to a text child."""
    buttons = {}
    edits = []
    sliders = []
    mobile = False
    for node in native.get("nodes", []):
        role = node["role"]
        left, top, width, height = node["rect"]
        if top + height <= 0 or left + width <= 0:
            continue
        mobile |= role.startswith("android.")
        if role in ("EditControl", "android.widget.EditText"):
            edits.append(node["rect"])
        if role in ("SliderControl", "android.widget.SeekBar"):
            sliders.append(node["rect"])
        if role not in ("ButtonControl", "ListItemControl", "TabItemControl",
                        "android.widget.Button", "android.widget.RadioButton", "android.widget.Switch", "CheckBoxControl") and not (
                            role == "android.view.View" and node.get("clickable")):
            continue
        title = re.split(r"[，\n]", node["name"], 1)[0]
        candidates = buttons.setdefault(title, [])
        if node["rect"] not in candidates:
            candidates.append(node["rect"])
    by_name = {
        "home": {"自动识别本地游戏":"scan-local-games", "启动已选游戏":"top-launch-game",
                 "添加游戏":"top-add-game", "打包游戏":"top-package-game",
                 "AI 工作台":"top-ai-workbench", "设置":"top-settings"},
        "projects": {"兼容性测试中心":"open-compatibility-lab", "打包记录":"open-package-history",
                     "打包选中游戏":"projects-package-game", "添加游戏":"projects-add-game",
                     "查看全部":"projects-open-package-history"},
        "settings": {"完整设置":"launcher-settings-full", "引擎与外置应用状态":"open-engine-status",
                     "资源搜索":"open-resource-search"},
        "resources": {"下载管理":"resources-downloads", "重新读取资源库":"resources-refresh"},
        "compatibility": {"添加游戏":"compatibility-lab-add-game", "刷新历史运行":"compatibility-lab-refresh"},
        "ai-workbench": {"API 配置":"ai-workbench-configure", "测试 API":"ai-workbench-test-api",
                         "发送任务":"ai-workbench-send", "选择游戏":"ai-workbench-game-selector"},
        "ai-config": {"取消":"ai-config-cancel", "保存":"ai-config-save"},
        "engine-status": {"重新检查":"refresh-engine-status", "关闭":"engine-status-close"},
        "downloads": {"导入文件或压缩包":"downloads-import", "刷新下载":"downloads-refresh"},
    }
    mapping = by_name.get(page, {}).copy()
    if page not in ("home", "projects", "resources", "settings", "package", "engine-status"):
        mapping["返回"] = "app-page-header-auto-back"
    if page == "settings-full":
        mapping["OpenGL/GLES"] = "app_anchored_dropdown_trigger"
    if page == "appearance":
        mapping.update({"跟随系统主题":"follow-system-theme","减少动画":"reduce-motion",
                        "减少动态效果":"reduce-motion"})
    if page == "translation":
        mapping.update({"自动翻译":"screen-translation-auto-switch",
                        "覆盖原文文字":"screen-translation-region-overlay",
                        "添加 API":"screen-translation-add-profile"})
        for label in buttons:
            if re.fullmatch(r"\d+(?:\.\d+)? s", label):
                mapping[label] = "screen-translation-interval"
    if page in ("settings-full", "resource-settings", "appearance", "performance", "upscaling",
                "interpolation", "floating", "translation", "virtual-controls", "touch", "wine", "pc-engine"):
        mapping.update({"恢复默认":"app-settings-restore-defaults", "保存":"app-settings-save"})
    result = {}
    if page == "resources" and len(edits) == 1:
        result["resources-search-field"] = edits[0]
    if page == "ai-config" and len(edits) == 3:
        result.update(zip(("ai-config-endpoint", "ai-config-model", "ai-config-credential"), edits))
    if page == "ai-config" and len(sliders) == 1:
        result["ai-config-temperature"] = sliders[0]
    if page == "resource-settings" and len(sliders) == 1:
        result["resource-search-concurrency"] = sliders[0]
    if mobile:
        if page in ("upscaling", "floating", "touch"):
            titles = {}
            for node in native["nodes"]:
                if node.get("sliderTitle"):
                    titles.setdefault(node["sliderTitle"], []).append(node["rect"])
            for title, rects in titles.items():
                if len(rects) == 1:
                    result["slider/" + title] = rects[0]
        # Include every additional uniquely labeled, visible action on both
        # platforms' Android accessibility trees. Do not match text to a button.
        for label, candidates in buttons.items():
            if label and label not in mapping and len(candidates) == 1 and page != "package":
                result["action/" + label] = candidates[0]
    for name, key in mapping.items():
        candidates = buttons.get(name, [])
        if len(candidates) > 1 and page == "home" and buttons.get("打包游戏"):
            # The global sidebar, top bar and empty-state all offer Add.
            _, top, _, h = buttons["打包游戏"][0]
            candidates = [rect for rect in candidates if top <= rect[1]+rect[3]/2 < top+h]
        if len(candidates) > 1 and page == "projects" and buttons.get("打包选中游戏"):
            candidates = [r for r in candidates if r[1] >= buttons["打包选中游戏"][0][1]]
        if len(candidates) > 1 and page == "appearance" and name == "恢复默认" and buttons.get("保存"):
            # The text-scale reset is a second button in the body, not the toolbar.
            _, top, _, h = buttons["保存"][0]
            candidates = [r for r in candidates if top <= r[1]+r[3]/2 < top+h]
        if len(candidates) > 1 and page == "engine-status" and name == "关闭":
            # Flutter also exposes a full-screen dismissal barrier.
            candidates = [r for r in candidates if r[2] < native["width"]]
        if len(candidates) == 1:
            result[key] = candidates[0]
    return result


def compare(left, right):
    count = left.shape[0] * left.shape[1]
    if count == 0:
        raise ValueError("Empty region")
    delta = np.abs(left.astype(np.int16) - right.astype(np.int16))
    changed = np.any(delta != 0, axis=2)
    different = int(changed.sum())
    return {
        "pixels":count,
        "differentPixels":different,
        "differentBytes":int(np.count_nonzero(delta)),
        "exactPixels":count - different,
        "exactPercent":round(100 * (count - different) / count, 5),
        "maxChannelDifference":int(delta.max()),
        "meanAbsoluteChannelDifference":round(float(delta.mean()), 5),
    }


def measure(args):
    reference, actual = pixels(args.reference), pixels(args.actual)
    if reference.shape != actual.shape:
        raise ValueError(f"Unmatched native dimensions {reference.shape} and {actual.shape}")
    height, width = reference.shape[:2]
    settings = geometry(args.geometry, width, height)
    if (settings["width"], settings["height"]) != (width, height):
        raise ValueError("Widget geometry is not for these screenshot dimensions")
    report = {
        "reference":args.reference.name,
        "actual":args.actual.name,
        "width":width, "height":height,
        "pixelRatio":settings["pixelRatio"],
        "wholeClient":compare(reference, actual),
        "regions":{},
    }
    for key, bounds in settings["fields"].items():
        x, y, w, h = bounds
        left, top = int(np.floor(x)), int(np.floor(y))
        right, bottom = int(np.ceil(x + w)), int(np.ceil(y + h))
        if not (0 <= left < right <= width and 0 <= top < bottom <= height):
            continue
        crop = np.s_[top:bottom, left:right]
        report["regions"][key] = {
            "referenceBounds":bounds,
            **compare(reference[crop], actual[crop]),
        }
    if args.native_geometry:
        actual_geometry = geometry(args.native_geometry, width, height)
        if (actual_geometry["width"], actual_geometry["height"]) != (width, height):
            raise ValueError("Native geometry is not for these screenshot dimensions")
        native = actual_geometry["fields"].copy()
        page = settings.get("page", "package" if "package-editor-dialog" in settings["fields"] else "")
        controls = control_keys(page, actual_geometry) if page else {}
        native.update(controls)
        if page == "package":
            # Windows exposes the child menu, not the surrounding InputDecorator.
            # Only pair it when Flutter actually measured the corresponding hit area.
            for key in ("package-editor-target-fps", "package-editor-cpu-affinity"):
                inner = key + "/trigger"
                if inner in settings["fields"] and key in native:
                    native[inner] = native.pop(key)
        report["newOnly"] = sorted(set(native) - set(settings["fields"]))
        report["referenceOnly"] = sorted(set(settings["fields"]) - set(native))
        for key, value in report["regions"].items():
            if key not in native:
                value["nativeBounds"] = None
                continue
            value["nativeBounds"] = native[key]
            value["deltaXYWH"] = [round(b-a, 4) for a,b in zip(
                value["referenceBounds"], native[key], strict=True)]
        pairs = [region["deltaXYWH"] for region in report["regions"].values() if "deltaXYWH" in region]
        report["matchedBounds"] = len(pairs)
        report["identicalBounds"] = sum(not any(values) for values in pairs)
        report["unmatchedVisibleReference"] = sorted(
            name for name, region in report["regions"].items() if region["nativeBounds"] is None
        )
        if page:
            # A Text widget's glyph bounds are not its parent's hit area.
            # Keep generic label matches for diagnosis only.
            keys = set(controls)
            if page == "package":
                keys.update(key for key in settings["fields"] if key.startswith("package-editor-"))
                keys.update(("取消","生成","打包游戏编辑","手动选择打包引擎","Android 高级参数",
                             "advanced-parameters-trigger"))
            aligned = {k:v["deltaXYWH"] for k,v in report["regions"].items()
                       if k in keys and "deltaXYWH" in v}
            report["pairedControls"] = {
                "count":len(aligned), "identical":sum(not any(d) for d in aligned.values()),
                "deltaXYWH":aligned,
            }
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for arg in ("reference", "actual", "geometry", "native-geometry"):
        parser.add_argument("--" + arg, type=Path, required=arg != "native-geometry")
    print(json.dumps(measure(parser.parse_args()), ensure_ascii=False, indent=2))
