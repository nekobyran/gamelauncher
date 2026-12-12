"""Export Ikemen character portraits using the local Elecbyte SFF2PNG tool.

The SFF index layout and first-entry behavior were checked against
https://github.com/ikemen-engine/Ikemen-GO/blob/develop/src/image.go.
Image decoding is performed by SFF2PNG and the installed Pillow package.
"""

import concurrent.futures
import ctypes
import io
import json
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont


if len(sys.argv) < 4 or sys.argv[4:] not in ([], ["--resume-failed"]):
    raise SystemExit("Usage: Extract-IkemenPortraits.py RELEASE OUTPUT SFF2PNG [--resume-failed]")
RELEASE, OUTPUT, SFF2PNG = (Path(arg).resolve() for arg in sys.argv[1:4])
TEMP_ROOT = Path(__file__).resolve().parents[2] / "test" / "shortterm"
FONT = Path(r"C:\Windows\Fonts\msyh.ttc")
SPRITE_LINE = re.compile(r"^\s*9000\s*,\s*(1|2)\s*,\s*(.*?)\s*,", re.M)
MEMORY_LOCK = threading.Lock()


class MemoryStatus(ctypes.Structure):
    _fields_ = [("length", ctypes.c_ulong), ("load", ctypes.c_ulong)] + [
        (name, ctypes.c_ulonglong)
        for name in ("total_phys", "avail_phys", "total_page", "avail_page", "total_virtual", "avail_virtual", "avail_extended")
    ]


def wait_for_memory():
    while True:
        info = MemoryStatus()
        info.length = ctypes.sizeof(info)
        if not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(info)):
            raise ctypes.WinError()
        if info.load < 80 and info.avail_page >= 4 * 1024**3:
            return
        time.sleep(5)


def actor_sprite_path(actor):
    definition = RELEASE / "chars" / actor["def"]
    text = definition.read_bytes().decode("latin-1")
    section = re.search(r"(?ims)^\s*\[files\]\s*(.*?)(?=^\s*\[|\Z)", text)
    match = re.search(r"(?im)^\s*sprite\s*=\s*([^;\r\n]+)", section.group(1) if section else "")
    if not match:
        raise ValueError(f"No sprite assignment in {definition}")
    sprite = definition.parent / match.group(1).strip().strip('"').replace("\\", "/")
    if not sprite.is_file():
        raise FileNotFoundError(sprite)
    return sprite


def sprite_records(path):
    result = {1: [], 2: []}
    with path.open("rb") as stream:
        header = stream.read(512)
        if header[:12] != b"ElecbyteSpr\x00":
            raise ValueError(f"Not an SFF file: {path}")
        version = header[15]
        if version == 1:
            count, offset = struct.unpack_from("<II", header, 20)
            for index in range(count):
                stream.seek(offset)
                entry = stream.read(32)
                next_offset, size, x, y, group, number, link = struct.unpack_from("<IIhhHHH", entry)
                if group == 9000 and number in result:
                    result[number].append({"index": index, "axis": [x, y], "linked_index": link if size == 0 else None})
                if not next_offset:
                    break
                offset = next_offset
        elif version == 2:
            offset, count = struct.unpack_from("<II", header, 36)
            stream.seek(offset)
            for index in range(count):
                entry = stream.read(28)
                group, number, width, height, x, y, link, fmt, depth, pos, size, pal, flags = struct.unpack("<HHHHhhHBBIIHH", entry)
                if group == 9000 and number in result:
                    result[number].append({"index": index, "axis": [x, y], "linked_index": link if size == 0 else None})
        else:
            raise ValueError(f"Unsupported SFF version {version}: {path}")
    return version, result


def read_transparent_image(path):
    with Image.open(path) as source:
        source.load()
        if source.mode == "P":
            rgba = source.convert("RGBA")
            mask = Image.frombytes("L", source.size, bytes(0 if value == 0 else 255 for value in source.tobytes()))
            rgba.putalpha(ImageChops.darker(rgba.getchannel("A"), mask))
        else:
            rgba = source.convert("RGBA")
        return rgba


def remove_private_temp(path):
    resolved = path.resolve()
    if not path.name or not path.name.startswith("ikemen-portrait-extract-") or resolved.parent != TEMP_ROOT or not resolved.is_dir():
        raise RuntimeError(f"Unsafe temporary directory: {path}")
    shutil.rmtree(resolved)


def read_embedded_pngs(path, records):
    images = []
    with path.open("rb") as stream:
        header = stream.read(512)
        if header[15] != 2:
            raise ValueError("Direct embedded PNG recovery requires SFF v2")
        table_offset = struct.unpack_from("<I", header, 36)[0]
        literal_offset = struct.unpack_from("<I", header, 52)[0]
        translated_offset = struct.unpack_from("<I", header, 60)[0]
        for record in records:
            stream.seek(table_offset + record["index"] * 28)
            group, number, width, height, x, y, link, fmt, depth, offset, size, pal, flags = struct.unpack("<HHHHhhHBBIIHH", stream.read(28))
            if fmt not in (11, 12) or not size:
                raise ValueError(f"Target sprite {record['index']} is not a standalone true-color PNG")
            stream.seek((translated_offset if flags & 1 else literal_offset) + offset + 4)
            with Image.open(io.BytesIO(stream.read(size - 4))) as image:
                images.append(image.convert("RGBA"))
    return images


def extract_archive(path, records):
    temp = Path(tempfile.mkdtemp(prefix="ikemen-portrait-extract-", dir=TEMP_ROOT))
    try:
        with MEMORY_LOCK:
            wait_for_memory()
            process = subprocess.Popen([str(SFF2PNG), str(path), str(temp / "sprite")], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        output = process.communicate()[0]
        definition = temp / "sprite-sff.def"
        lines = SPRITE_LINE.findall(definition.read_text(encoding="mbcs", errors="replace")) if definition.is_file() else []
        selected = [name.strip().strip('"') for number, name in lines if number == "1"]
        if len(selected) == len(records[1]) and all(Path(name).is_file() for name in selected):
            if process.returncode:
                print(f"Recovered target sprites before SFF2PNG stopped: {path}", flush=True)
            return [read_transparent_image(Path(name)) for name in selected]
        if process.returncode:
            try:
                images = read_embedded_pngs(path, records[1])
                print(f"Recovered target sprites as embedded PNG: {path}", flush=True)
                return images
            except (ValueError, OSError) as error:
                raise RuntimeError(f"SFF2PNG exit {process.returncode}, recovery failed: {error}") from error
        raise RuntimeError(f"9000,1 count differs between SFF ({len(records[1])}) and SFF2PNG ({len(selected)}): {path}")
    finally:
        remove_private_temp(temp)


def create_indexes(assets):
    columns, rows = 7, 7
    cell_width, cell_height = 180, 210
    font = ImageFont.truetype(str(FONT), 15)
    number_font = ImageFont.truetype(str(FONT), 18)
    pages = []
    for page_start in range(0, len(assets), columns * rows):
        page_assets = assets[page_start:page_start + columns * rows]
        page_rows = (len(page_assets) + columns - 1) // columns
        page = Image.new("RGB", (columns * cell_width, page_rows * cell_height), (245, 246, 248))
        draw = ImageDraw.Draw(page)
        for position, asset in enumerate(page_assets):
            x = (position % columns) * cell_width
            y = (position // columns) * cell_height
            draw.rectangle((x + 5, y + 5, x + 175, y + 205), fill=(255, 255, 255), outline=(214, 218, 223))
            for cy in range(y + 30, y + 170, 10):
                for cx in range(x + 15, x + 165, 10):
                    color = (232, 234, 237) if (((cx - x - 15) // 10 + (cy - y - 30) // 10) % 2) else (250, 250, 250)
                    draw.rectangle((cx, cy, min(cx + 9, x + 164), min(cy + 9, y + 169)), fill=color)
            thumb = asset["image"].copy()
            thumb.thumbnail((150, 140), Image.Resampling.LANCZOS)
            page.paste(thumb, (x + 15 + (150 - thumb.width) // 2, y + 30 + (140 - thumb.height) // 2), thumb)
            draw.text((x + 12, y + 7), f"#{asset['id']:03}", fill=(25, 30, 36), font=number_font)
            labels = list(dict.fromkeys(asset["labels"]))
            label = labels[0] if labels else ""
            if len(label) > 11:
                label = label[:10] + "…"
            if len(labels) > 1:
                label += f" +{len(labels)-1}"
            draw.text((x + 12, y + 177), label, fill=(35, 40, 46), font=font)
        page_name = f"index-{len(pages)+1:02}.png"
        page.save(OUTPUT / page_name)
        pages.append(page_name)
    return pages


def main():
    if OUTPUT.exists():
        raise FileExistsError(f"Output already exists, not overwriting: {OUTPUT}")
    actors = json.loads((RELEASE / "data" / "mugen-ikemen-map.json").read_text(encoding="utf-8-sig"))["actors"]
    archives = {}
    for actor in actors:
        path = actor_sprite_path(actor)
        if path not in archives:
            version, records = sprite_records(path)
            archives[path] = {"version": version, "records": records}
    print(f"actors={len(actors)} archives={len(archives)}", flush=True)
    failures = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        pending = {pool.submit(extract_archive, path, entry["records"]): path for path, entry in archives.items()}
        for completed, future in enumerate(concurrent.futures.as_completed(pending), 1):
            path = pending[future]
            try:
                archives[path]["images"] = future.result()
            except Exception as error:
                failures[path] = str(error)
                print(f"FAILED {path}: {error}", flush=True)
            if completed % 10 == 0 or completed == len(pending):
                print(f"processed={completed}/{len(pending)} failed={len(failures)}", flush=True)

    assets = []
    mapped_actors = []
    for actor in actors:
        path = actor_sprite_path(actor)
        entry = archives[path]
        mapped = {**actor, "sff": path.relative_to(RELEASE).as_posix(), "sffVersion": entry["version"],
                  "sprite9000_1": [], "sprite9000_2": entry["records"][2]}
        if path in failures:
            mapped["error"] = failures[path]
        else:
            for ordinal, (record, image) in enumerate(zip(entry["records"][1], entry["images"])):
                pixels = image.tobytes()
                match = next((item for item in assets if item["image"].size == image.size and item["pixels"] == pixels), None)
                if match is None:
                    match = {"id": len(assets) + 1, "image": image, "pixels": pixels, "labels": [], "uses": []}
                    assets.append(match)
                match["labels"].append(actor["label"])
                match["uses"].append({"newCell": actor["newCell"], "label": actor["label"], "spriteIndex": record["index"], "primary": ordinal == 0})
                mapped["sprite9000_1"].append({**record, "portrait": match["id"], "primary": ordinal == 0})
        mapped_actors.append(mapped)

    OUTPUT.mkdir(parents=True, exist_ok=False)
    (OUTPUT / "portraits").mkdir()
    for item in assets:
        item["image"].save(OUTPUT / "portraits" / f"{item['id']:03}.png")
    indexes = create_indexes(assets)
    primary_ids = {record["portrait"] for actor in mapped_actors for record in actor["sprite9000_1"] if record["primary"]}
    manifest = {
        "sourceMap": "data/mugen-ikemen-map.json",
        "sourceRelease": RELEASE.name,
        "extractionTool": "Elecbyte SFF2PNG v0.2 and Pillow for embedded true-color PNG recovery",
        "deduplication": "Direct equality of width, height and RGBA pixel bytes without hashes",
        "indexedTransparency": "Palette index 0 is transparent",
        "duplicateSpritePolicy": "First 9000,1 entry is primary, later entries are retained",
        "actorCount": len(actors), "archiveCount": len(archives),
        "actorsWith9000_2": sum(bool(actor["sprite9000_2"]) for actor in mapped_actors),
        "actorsWithDuplicate9000_1": sum(len(archives[actor_sprite_path(actor)]["records"][1]) > 1 for actor in actors),
        "uniquePortraitCount": len(assets), "uniquePrimaryPortraitCount": len(primary_ids),
        "failedArchiveCount": len(failures), "indexPages": indexes,
        "fullyOpaquePortraits": [item["id"] for item in assets if item["image"].getchannel("A").getextrema() == (255, 255)],
        "portraits": [{"id": item["id"], "file": f"portraits/{item['id']:03}.png", "size": list(item["image"].size), "uses": item["uses"]} for item in assets],
        "actors": mapped_actors,
    }
    (OUTPUT / "portrait-map.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"actors={len(actors)} unique_portraits={len(assets)} unique_primary={len(primary_ids)} failures={len(failures)} output={OUTPUT}", flush=True)
    if failures:
        raise SystemExit(1)


def resume_failed():
    map_file = OUTPUT / "portrait-map.json"
    manifest = json.loads(map_file.read_text(encoding="utf-8"))
    actors = manifest["actors"]
    assets = []
    for item in manifest["portraits"]:
        with Image.open(OUTPUT / item["file"]) as source:
            image = source.convert("RGBA")
        assets.append({"id": item["id"], "image": image, "pixels": image.tobytes(),
                       "labels": [use["label"] for use in item["uses"]], "uses": item["uses"]})
    original_count = len(assets)
    recovered = {}
    failures = {}
    for actor in actors:
        if "error" not in actor:
            continue
        path = RELEASE / actor["sff"]
        if path not in recovered and path not in failures:
            try:
                version, records = sprite_records(path)
                recovered[path] = (records, extract_archive(path, records))
            except Exception as error:
                failures[path] = str(error)
                print(f"FAILED {path}: {error}", flush=True)
        if path in failures:
            actor["error"] = failures[path]
            continue
        records, images = recovered[path]
        actor.pop("error")
        for ordinal, (record, image) in enumerate(zip(records[1], images)):
            pixels = image.tobytes()
            match = next((item for item in assets if item["image"].size == image.size and item["pixels"] == pixels), None)
            if match is None:
                match = {"id": len(assets) + 1, "image": image, "pixels": pixels, "labels": [], "uses": []}
                assets.append(match)
            match["labels"].append(actor["label"])
            match["uses"].append({"newCell": actor["newCell"], "label": actor["label"], "spriteIndex": record["index"], "primary": ordinal == 0})
            actor["sprite9000_1"].append({**record, "portrait": match["id"], "primary": ordinal == 0})

    for item in assets[original_count:]:
        with (OUTPUT / "portraits" / f"{item['id']:03}.png").open("xb") as stream:
            item["image"].save(stream, format="PNG")
    primary_ids = {record["portrait"] for actor in actors for record in actor["sprite9000_1"] if record["primary"]}
    old_indexes = manifest["indexPages"]
    indexes = create_indexes(assets)
    for name in old_indexes:
        if name not in indexes:
            old = OUTPUT / name
            if not name or not re.fullmatch(r"index-\d+\.png", name) or old.absolute().parent != OUTPUT.absolute() or old.resolve().parent != OUTPUT.resolve() or not old.is_file():
                raise RuntimeError(f"Unsafe obsolete index path: {old}")
            old.unlink()
    manifest.update({
        "extractionTool": "Elecbyte SFF2PNG v0.2 and Pillow for embedded true-color PNG recovery",
        "uniquePortraitCount": len(assets), "uniquePrimaryPortraitCount": len(primary_ids),
        "failedArchiveCount": len(failures), "indexPages": indexes,
        "fullyOpaquePortraits": [item["id"] for item in assets if item["image"].getchannel("A").getextrema() == (255, 255)],
        "portraits": [{"id": item["id"], "file": f"portraits/{item['id']:03}.png", "size": list(item["image"].size), "uses": item["uses"]} for item in assets],
    })
    map_file.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"actors={len(actors)} unique_portraits={len(assets)} unique_primary={len(primary_ids)} failures={len(failures)} output={OUTPUT}", flush=True)
    if failures:
        raise SystemExit(1)


if __name__ == "__main__":
    if sys.argv[4:]:
        resume_failed()
    else:
        main()
