"""Inspect the signed output independently of the Rust writer. Byte comparisons
are streamed from the APK so large games need no unpacked staging copy."""
import argparse
import json
import re
import struct
import zipfile
from pathlib import Path

def equal_streams(left, right, label):
    while True:
        a = left.read(1024 * 1024)
        b = right.read(1024 * 1024)
        if a != b:
            raise ValueError("Content differs in " + label)
        if not a:
            return

def signature(name):
    return re.fullmatch(r"META-INF/(?:MANIFEST\.MF|SIG-[^/]*|[^/]+\.(?:SF|DSA|RSA|EC))", name, re.I)

def compressed_entry(archive, entry):
    archive.fp.seek(entry.header_offset)
    header = archive.fp.read(30)
    if header[:4] != b"PK\x03\x04":
        raise ValueError("Invalid ZIP file header " + entry.filename)
    name_bytes, extra_bytes = struct.unpack_from("<HH", header, 26)
    archive.fp.seek(name_bytes + extra_bytes, 1)
    remaining = entry.compress_size
    while remaining:
        data = archive.fp.read(min(remaining, 1024 * 1024))
        if not data:
            raise ValueError("Truncated ZIP entry " + entry.filename)
        remaining -= len(data)
        yield data

def compare_raw(shell, output, original):
    new = output.getinfo(original.filename)
    for field in ("compress_type", "compress_size", "file_size", "CRC"):
        if getattr(original, field) != getattr(new, field):
            raise ValueError(f"{field} changed in {original.filename}")
    for a, b in zip(compressed_entry(shell, original), compressed_entry(output, new), strict=True):
        if a != b:
            raise ValueError("Compressed data differs in " + original.filename)

def loader_contents(blob, app):
    offset = struct.unpack_from("<Q", blob, 32)[0]
    stride, count = struct.unpack_from("<HH", blob, 54)
    headers = [offset + n * stride for n in range(count)]
    header, = [p for p in headers if struct.unpack_from("<I", blob, p)[0] == 3]
    start = struct.unpack_from("<Q", blob, header + 8)[0]
    size = struct.unpack_from("<Q", blob, header + 32)[0]
    interp = blob[start:start + size].rstrip(b"\0")
    if interp != f"/data/data/{app}/files/ld.so".encode("ascii"):
        raise ValueError("Unexpected Box64 interpreter path")
    return blob[:start], blob[start + size:]

def overlay(metadata):
    settings = metadata["runtimeSettingsSnapshot"]
    defaults = {
        "runtimeFloatingBallOpacity": 0.92, "runtimeFloatingBallScale": 1.0,
        "runtimeVirtualControlsOpacity": 0.88, "runtimeVirtualControlsScale": 1.0,
        "runtimeVirtualControlsEnabled": False, "runtimeMenuDockSide": "right",
        "runtimeFpsLimitEnabled": False, "runtimeFpsLimitValue": 0,
        "runtimeCpuAffinityMode": "auto", "runtimeTouchMode": "direct",
        "runtimeUpscaleMode": "off", "runtimeFrameInterpolationMode": "off",
        "runtimeUpscaleSharpnessLevel": 45,
    }
    result = {}
    for key, default in defaults.items():
        value = settings.get(key, default)
        if isinstance(default, bool):
            value = str(value).lower() in ("true", "1", "yes", "on")
        elif isinstance(default, (int, float)):
            value = float(value)
        result[key] = value
    return result

def compare_reference_shell(reference, output, root):
    def entries(archive):
        return {item.filename:item for item in archive.infolist() if not item.is_dir()
                and not item.filename.startswith(root) and not signature(item.filename)}
    old, new = entries(reference), entries(output)
    shared = sorted(old.keys() & new.keys())
    same_raw = 0
    same_content = 0
    changed = []
    build_ids = []
    for name in shared:
        a, b = old[name], new[name]
        if (a.compress_type == b.compress_type and a.compress_size == b.compress_size
                and a.file_size == b.file_size
                and all(x == y for x, y in zip(compressed_entry(reference, a),
                                                compressed_entry(output, b), strict=True))):
            same_raw += 1
            same_content += 1
            continue
        if a.file_size == b.file_size:
            with reference.open(a) as left, output.open(b) as right:
                while True:
                    chunk = left.read(1024 * 1024)
                    if chunk != right.read(1024 * 1024):
                        break
                    if not chunk:
                        same_content += 1
                        break
                if not chunk:
                    continue
            if name.endswith(".so"):
                left, right = reference.read(a), output.read(b)
                # An NT_GNU_BUILD_ID note is separate from executable code.
                note = struct.pack("<III", 4, 20, 3) + b"GNU\0"
                start = left.find(note) + len(note)
                if (start >= len(note) and left[:start] == right[:start]
                        and left[start+20:] == right[start+20:]):
                    build_ids.append(name)
        changed.append(name)
    return {"sharedEntries":len(shared), "sameRawEntries":same_raw,
            "sameExpandedEntries":same_content, "changedEntries":changed,
            "onlyGnuBuildIdChanged":build_ids, "removed":sorted(old.keys()-new.keys()),
            "added":sorted(new.keys()-old.keys())}

def compare_reference(path, manifest, root, output):
    with zipfile.ZipFile(path) as reference:
        original = json.loads(reference.read(root + "manifest.json").decode("utf-8-sig"))
        shell = compare_reference_shell(reference, output, root)
    old, new = original["launcherPackageMetadata"], manifest["launcherPackageMetadata"]
    def records(doc):
        return {f["path"]:(f["sizeBytes"], f["sha256"].lower()) for f in doc["files"]}
    old_files, new_files = records(original), records(manifest)
    def diff(a, b):
        return sorted(k for k in a.keys() | b.keys() if a.get(k) != b.get(k))
    return {
        "runtimeDifferences": diff(original["runtime"], manifest["runtime"]),
        "overlayDifferences": diff(overlay(old), overlay(new)),
        "identicalProfile": old.get("builtInVirtualControlProfile") == new.get("builtInVirtualControlProfile"),
        "sameEntry": original["startFile"] == manifest["startFile"],
        "sameTitle": original["title"] == manifest["title"],
        "shell":shell,
        "gameManifest":{"oldFiles":len(old_files),"newFiles":len(new_files),
                        "onlyOld":sorted(old_files.keys()-new_files.keys()),
                        "onlyNew":sorted(new_files.keys()-old_files.keys()),
                        "changed":sorted(name for name in old_files.keys() & new_files.keys()
                                         if old_files[name] != new_files[name])},
    }

def compare(args):
    with zipfile.ZipFile(args.shell) as shell, zipfile.ZipFile(args.apk) as output:
        if len(set(output.namelist())) != len(output.namelist()):
            raise ValueError("Duplicate APK file names")
        root = "assets/gamelaucher_packed_game/"
        manifest = json.loads(output.read(root + "manifest.json"))
        comparison = compare_reference(args.reference, manifest, root, output) if args.reference else None
        info = manifest["launcherPackageMetadata"]
        if info["packageApplicationId"] != args.package or info["packageGameTitle"] != manifest["title"]:
            raise ValueError("Application identity mismatch")
        if root + "launcher-owned-template.json" in output.namelist():
            raise ValueError("Template marker leaked into final APK")
        if args.profile:
            wanted = json.loads(args.profile.read_text(encoding="utf-8-sig"))
            if wanted != info["builtInVirtualControlProfile"]:
                raise ValueError("Built-in virtual control profile differs from input")
        expected = {p.relative_to(args.game).as_posix() for p in args.game.rglob("*")
                    if p.is_file() and not set(part.lower() for part in p.parts) & {".git", ".svn", ".hg"}
                    and p.name.lower() not in ("thumbs.db", "desktop.ini", ".ds_store")}
        files = {record["path"]:record for record in manifest["files"]}
        if len(files) != len(manifest["files"]) or set(files) != expected or manifest["startFile"] not in files:
            raise ValueError("Game source file list or entry point mismatch")
        prefix = "assets/" + manifest["gameAssetRoot"] + "/"
        names = set(output.namelist())
        aliases = 0
        total = 0
        physical = 0
        for name, record in files.items():
            path = args.game / name
            size = path.stat().st_size
            if size != record["sizeBytes"]:
                raise ValueError("Game file size mismatch " + name)
            total += size
            target = record.get("aliasOf", name)
            if target != name:
                if target not in files or "aliasOf" in files[target] or prefix + name in names:
                    raise ValueError("Broken alias " + name)
                aliases += 1
            else:
                physical += size
            with path.open("rb") as original, output.open(prefix + target) as asset:
                equal_streams(original, asset, name)
        if total != manifest["totalSizeBytes"] or len([x for x in names if x.startswith(prefix)]) != len(files) - aliases:
            raise ValueError("Game asset count or size mismatch")
        copied = []
        copied_bytes = 0
        icons = []
        dex = []
        for entry in shell.infolist():
            name = entry.filename
            if entry.is_dir() or signature(name) or name.startswith(root) or name in ("resources.arsc", "AndroidManifest.xml"):
                continue
            if name == "lib/arm64-v8a/libbox64.so" and manifest["runtime"]["containerVariant"] == "glibc":
                if loader_contents(shell.read(name), args.template_id) != loader_contents(output.read(name), args.package):
                    raise ValueError("Box64 changed outside PT_INTERP")
                continue
            if name.startswith("res/") and name.endswith(".png") and shell.read(name) != output.read(name):
                icons.append(name)
                continue
            compare_raw(shell, output, entry)
            copied_bytes += entry.compress_size
            copied.append(name)
            if re.fullmatch(r"classes\d*\.dex", name):
                dex.append(name)
        if not dex:
            raise ValueError("Missing original DEX")
        old_table = shell.read("resources.arsc")
        new_table = output.read("resources.arsc")
        field = args.template_id.encode("utf-16le").ljust(256, b"\0")
        replacement = args.package.encode("utf-16le").ljust(256, b"\0")
        if old_table.count(field) != 1 or old_table.replace(field, replacement) != new_table:
            raise ValueError("Resources changed outside the fixed app package field")
        return {"apk": str(args.apk), "size": args.apk.stat().st_size, "application":args.package,
                "entry":manifest["startFile"], "format":manifest["packageFormat"],"logicalFiles":len(files),
                "logicalBytes":total, "storedFiles":len(files)-aliases, "storedSourceBytes":physical,
                "aliasedFiles":aliases,"deduplicatedBytes":total-physical,"gameByteDifferences":0,
                "matchingShellEntries":len(copied), "matchingRawCompressedBytes":copied_bytes,
                "reference":comparison,
                "dexIdentical":dex,
                "unchangedResourceIds":True,"editedIconPaths":sorted(icons),
                "controlElements":len((info.get("builtInVirtualControlProfile") or {}).get("elements",[])),
                "runtime":{k:manifest["runtime"][k] for k in ("androidAbi","containerVariant","wineVersion","screenSize","emulator","graphicsDriver","displayRenderer","dxwrapper")}}

if __name__=="__main__":
    parser = argparse.ArgumentParser()
    for opt in ["shell","apk","game","profile","reference"]:
        parser.add_argument("--"+opt, type=Path, required=opt in ("shell", "apk", "game"))
    parser.add_argument("--package", required=True)
    parser.add_argument("--template-id", default="app.gamelauncher.template")
    print(json.dumps(compare(parser.parse_args()),ensure_ascii=False,indent=2))
