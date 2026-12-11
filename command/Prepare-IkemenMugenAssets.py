"""Prepare a separate Ikemen GO asset overlay from an installed MUGEN game."""

import argparse
import filecmp
import json
import math
from pathlib import Path
import re
import shutil
import struct
from zipfile import ZipFile


SKIP_EXTENSIONS = {".exe", ".dll", ".bat", ".ps1", ".lnk", ".db"}


def section_lines(text, name):
    active = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and "]" in stripped:
            if active:
                return
            active = stripped[1:stripped.index("]")].strip().lower() == name.lower()
            continue
        if active and stripped and not stripped.startswith(";"):
            yield stripped.split(";", 1)[0].strip()


def replace_section(text, name, entries):
    pattern = re.compile(r"(?im)^(\[" + re.escape(name) + r"\][^\r\n]*)(?:\r?\n|$)")
    match = pattern.search(text)
    if not match:
        raise ValueError(f"官方选角表缺少 [{name}]")
    next_section = re.search(r"(?m)^\[[^\]\r\n]+\]", text[match.end():])
    end = match.end() + next_section.start() if next_section else len(text)
    return text[:match.start()] + match.group(1) + "\n" + "\n".join(entries) + "\n\n" + text[end:]


def copy_file(source, destination, copied):
    if source.suffix.lower() in SKIP_EXTENSIONS:
        return
    if destination in copied:
        return
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)
    copied.add(destination)


def copy_tree(source, destination, copied):
    for file in source.rglob("*"):
        if file.is_file():
            copy_file(file, destination / file.relative_to(source), copied)


def write_lifebar_name(source, destination):
    # Ikemen GO 1.0 falls back to DisplayName on the lifebar. Keep the legacy
    # command notes for selection and give the narrow HUD its own short name.
    contents = source.read_bytes()
    info = re.search(rb"(?ims)^(?:\xef\xbb\xbf)?[ \t]*\[info\][^\r\n]*\r?\n(.*?)(?=^[ \t]*\[|\Z)", contents)
    if not info:
        return False
    if re.search(rb"(?im)^[ \t]*lifebarname[ \t]*=", info[1]):
        return False
    display = re.search(rb'(?im)^[ \t]*displayname[ \t]*=[ \t]*"([^"\r\n]*)"[^\r\n]*(\r?\n|\Z)', info[1])
    if not display or b"\\n" not in display[1]:
        return False
    name = display[1].partition(b"\\n")[0].partition("｜".encode())[0]
    name = re.split(rb"\s*(?:\(|" + "（".encode() + rb")P[12]", name, maxsplit=1)[0].strip()
    if not name:
        raise ValueError(f"无法提取角色血条短名 {source}")
    newline = display[2] or b"\n"
    pos = info.start(1) + display.end()
    entry = (b"" if display[2] else newline) + b'LifebarName = "' + name + b'"' + newline
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(contents[:pos] + entry + contents[pos:])
    return True


def create_overlay(game, apk, output, cells):
    game = game.resolve(strict=True)
    apk = apk.resolve(strict=True)
    output = output.resolve()
    if output.exists():
        raise ValueError(f"覆盖层目录已存在，拒绝覆盖 {output}")
    select = (game / "data/select.def").read_text(encoding="utf-8-sig")
    roster = list(section_lines(select, "Characters"))
    characters = [(index, line.split(",", 1)[0].strip().replace("\\", "/"))
                  for index, line in enumerate(roster)
                  if line.split(",", 1)[0].strip().lower() != "randomselect"]
    if cells is not None:
        requested = set(cells)
        characters = [item for item in characters if item[0] in requested]
        if len(characters) != len(requested):
            raise ValueError("指定的原选角格不存在")
    if not characters:
        raise ValueError("选角表中没有可迁移的角色")

    stages = [line.split(",", 1)[0].strip().replace("\\", "/")
              for line in section_lines(select, "ExtraStages")]
    if not stages:
        raise ValueError("原选角表没有地图")
    for _, relative in characters:
        if not (game / "chars" / relative).is_file():
            raise FileNotFoundError(f"找不到角色 {relative}")
    for relative in stages:
        if not (game / relative).is_file():
            raise FileNotFoundError(f"找不到地图 {relative}")

    with ZipFile(apk) as archive:
        official_select = archive.read("assets/data/select.def").decode("utf-8")
        official_motif = archive.read("assets/data/ikemen1/system.def").decode("utf-8")
    entries = [f"{relative}, {stages[0]}" for _, relative in characters]
    entries.append("randomselect")
    official_select = replace_section(official_select, "Characters", entries)
    official_select = replace_section(official_select, "ExtraStages", stages)
    rows = max(10, math.ceil(len(entries) / 8))
    official_motif, count = re.subn(r"(?im)^rows[ \t]*=[ \t]*10[ \t\r]*$", f"rows = {rows}", official_motif, count=1)
    if count != 1:
        raise ValueError("官方选角网格格式已改变")

    output.mkdir(parents=True)
    copied = set()
    directories = set()
    for old_cell, relative in characters:
        source = game / "chars" / relative
        if source.parent not in directories:
            print(f"复制角色 {old_cell} {relative}", flush=True)
            copy_tree(source.parent, output / "chars" / source.parent.relative_to(game / "chars"), copied)
            directories.add(source.parent)
    for _, relative in characters:
        file = output / "chars" / relative
        write_lifebar_name(file, file)

    for relative in stages:
        source = game / relative
        copy_file(source, output / relative, copied)
        contents = source.read_text(encoding="utf-8-sig", errors="replace")
        for line in section_lines(contents, "BGdef"):
            key, separator, value = line.partition("=")
            if separator and key.strip().lower() == "spr":
                sprite = source.parent / value.strip().strip('"').replace("\\", "/")
                if not sprite.is_file():
                    raise FileNotFoundError(f"找不到地图精灵 {sprite}")
                copy_file(sprite, output / sprite.relative_to(game), copied)
    if (game / "sound").is_dir():
        copy_tree(game / "sound", output / "sound", copied)
    for relative in ("data/common1.cns", "data/mugen-showcase.bin",
                     "font/zh-ui-small.def", "font/mugen-vore-cute.ttf",
                     "font/OFL-ZCOOL-KuaiLe.txt", "font/OFL-Noto-Sans-SC.txt",
                     "font/README-mugen-vore-cute.md"):
        source = game / relative
        if source.is_file():
            copy_file(source, output / relative, copied)
    font_license = Path(__file__).with_name("SIL-OFL-1.1.txt")
    license_text = font_license.read_text(encoding="utf-8")
    (output / "font/mugen-vore-cute-OFL.txt").write_text(
        "Copyright 2018 The ZCOOL KuaiLe Project Authors\n"
        "Copyright 2014-2021 Adobe, Reserved Font Name Source\n\n" + license_text,
        encoding="utf-8", newline="\n")
    (output / "data").mkdir(parents=True, exist_ok=True)
    (output / "data/select.def").write_text(official_select, encoding="utf-8", newline="\n")
    (output / "data/ikemen1").mkdir(parents=True, exist_ok=True)
    (output / "data/ikemen1/system.def").write_text(official_motif, encoding="utf-8", newline="\n")
    mapping = {"actors": [{"oldCell": old, "newCell": new, "def": relative}
                          for new, (old, relative) in enumerate(characters)],
               "stages": stages}
    (output / "data/mugen-ikemen-map.json").write_text(
        json.dumps(mapping, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"完成 {len(characters)} 个角色，{len(stages)} 个地图，{len(copied)} 个复制文件")
    print(f"覆盖层 {output}")


def keyed_section(text, name):
    values = {}
    for line in section_lines(text, name):
        key, separator, value = line.partition("=")
        if separator:
            values[key.strip().lower()] = value.strip().strip('"')
    return values


def locate_file(name, directories):
    relative = name.replace("\\", "/")
    for directory in directories:
        candidate = directory / relative
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(f"找不到主题引用的文件 {name}")


def create_legacy_overlay(game, output, motif_relative, base_overlay):
    game = game.resolve(strict=True)
    output = output.resolve()
    if output.exists():
        raise ValueError(f"覆盖层目录已存在，拒绝覆盖 {output}")
    base_overlay = base_overlay.resolve(strict=True) if base_overlay else None
    motif_path = (game / motif_relative).resolve(strict=True)
    if not motif_path.is_relative_to(game):
        raise ValueError("主题不在游戏目录中")
    motif = motif_path.read_text(encoding="utf-8-sig")
    motif_files = keyed_section(motif, "Files")
    fight_path = locate_file(motif_files["fight"], [motif_path.parent, game / "data", game])
    fight = fight_path.read_text(encoding="utf-8-sig")
    fight_files = keyed_section(fight, "Files")
    fallback = game / "font/mugen-vore-cute.ttf"
    if not fallback.is_file():
        raise FileNotFoundError("缺少主题的中文替代字体")

    output.mkdir(parents=True)
    copied = set()

    def copy_legacy(source, destination):
        if base_overlay is not None:
            existing = base_overlay / destination.relative_to(output)
            if existing.is_file():
                if not filecmp.cmp(source, existing, shallow=False):
                    raise ValueError(f"基础覆盖层文件存在冲突 {destination.relative_to(output)}")
                return
        copy_file(source, destination, copied)

    def write_font(destination, text):
        if base_overlay is not None:
            existing = base_overlay / destination.relative_to(output)
            if existing.is_file():
                if existing.read_text(encoding="utf-8-sig") != text:
                    raise ValueError(f"基础覆盖层字体定义存在冲突 {destination.relative_to(output)}")
                return
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(text, encoding="utf-8", newline="\n")

    motif_dir = output / motif_path.parent.relative_to(game)
    fight_dir = output / fight_path.parent.resolve().relative_to(game)
    copy_legacy(motif_path, motif_dir / motif_path.name)
    copy_legacy(fight_path, fight_dir / fight_path.name)
    for key in ("spr", "snd"):
        name = motif_files[key]
        source = locate_file(name, [motif_path.parent, game / "data", game])
        copy_legacy(source, motif_dir / Path(name.replace("\\", "/")).name)
    for key in ("sff", "snd", "fightfx.sff", "fightfx.air", "common.snd"):
        name = fight_files[key]
        source = locate_file(name, [fight_path.parent, game / "data", game])
        copy_legacy(source, fight_dir / Path(name.replace("\\", "/")).name)

    font_names = {value for values in (motif_files, fight_files)
                  for key, value in values.items() if re.fullmatch(r"font\d+", key) and value}
    for name in sorted(font_names):
        descriptor = locate_file(name, [motif_path.parent, fight_path.parent, game / "data", game / "font"])
        text = descriptor.read_text(encoding="utf-8-sig")
        definition = keyed_section(text, "Def")
        font_name = definition["file"]
        try:
            source = locate_file(font_name, [descriptor.parent, game / "font", game / "data", game])
        except FileNotFoundError:
            if definition.get("type", "").lower() != "truetype":
                raise
            source = fallback
            text, count = re.subn(r"(?im)^file[ \t]*=[^\r\n]*", "File = " + fallback.name, text, count=1)
            if count != 1:
                raise ValueError(f"无法替换缺失的 TrueType 字体 {descriptor}")
            print(f"字体 {font_name} 不存在，使用 {fallback.name}")
        destination = output / "font" / descriptor.name
        write_font(destination, text)
        copy_legacy(source, output / "font" / source.name)
    for name in ("OFL-ZCOOL-KuaiLe.txt", "OFL-Noto-Sans-SC.txt", "README-mugen-vore-cute.md"):
        copy_legacy(game / "font" / name, output / "font" / name)
    for key, name in keyed_section(motif, "Music").items():
        if key.endswith(".bgm") and name:
            source = locate_file(name, [game, motif_path.parent, game / "sound"])
            copy_legacy(source, output / source.resolve().relative_to(game))
    print(f"原界面覆盖层 {output}")
    print(f"包含 {len(font_names)} 个字体定义及其实际资源")


def sfnt_checksum(data):
    padded = data + bytes(-len(data) % 4)
    return sum(value[0] for value in struct.iter_unpack(">I", padded)) & 0xFFFFFFFF


def create_font_fix(source, output):
    source = source.resolve(strict=True)
    output = output.resolve()
    if output.exists():
        raise ValueError(f"覆盖层目录已存在，拒绝覆盖 {output}")
    original = source.read_bytes()
    if original[:4] != b"\x00\x01\x00\x00":
        raise ValueError("需要 TrueType 字体")
    count = struct.unpack_from(">H", original, 4)[0]
    tables = {}
    for index in range(count):
        record = 12 + index * 16
        tag, _, offset, length = struct.unpack_from(">4sIII", original, record)
        if offset + length > len(original):
            raise ValueError("字体表超出文件范围")
        tables[tag] = (record, offset, length)
    _, head, head_length = tables[b"head"]
    maxp_record, maxp, maxp_length = tables[b"maxp"]
    _, prep, prep_length = tables[b"prep"]
    if head_length < 12 or maxp_length < 32:
        raise ValueError("字体的 head 或 maxp 表不完整")
    version, _ = struct.unpack_from(">IH", original, maxp)
    stack, instructions = struct.unpack_from(">HH", original, maxp + 24)
    prep_program = original[prep:prep + prep_length]
    if (version != 0x10000 or stack != 0 or instructions != 0
            or prep_program != bytes.fromhex("b8 01 ff 85 b0 04 8d")):
        raise ValueError("字体准备指令与预期问题不匹配")

    # The prep program needs one stack value, but maxp declared zero.
    patched = bytearray(original)
    struct.pack_into(">H", patched, maxp + 24, 1)
    maxp_checksum = sfnt_checksum(bytes(patched[maxp:maxp + maxp_length]))
    struct.pack_into(">I", patched, maxp_record + 4, maxp_checksum)
    struct.pack_into(">I", patched, head + 8, 0)
    adjustment = (0xB1B0AFBA - sfnt_checksum(bytes(patched))) & 0xFFFFFFFF
    struct.pack_into(">I", patched, head + 8, adjustment)
    if sfnt_checksum(bytes(patched)) != 0xB1B0AFBA:
        raise ValueError("字体结构校验失败")
    allowed = set(range(maxp + 24, maxp + 26))
    allowed.update(range(maxp_record + 4, maxp_record + 8))
    allowed.update(range(head + 8, head + 12))
    changed = [index for index, (old, new) in enumerate(zip(original, patched)) if old != new]
    if len(patched) != len(original) or any(index not in allowed for index in changed):
        raise ValueError("字体修改范围不符合预期")

    destination = output / "font" / source.name
    destination.parent.mkdir(parents=True)
    with destination.open("xb") as stream:
        stream.write(patched)
    if destination.read_bytes() != patched:
        raise OSError("字体覆盖层写入不完整")
    print(f"字体覆盖层 {output}")
    print(f"TrueType 栈容量 0 -> 1，更新 {len(changed)} 个字节")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path)
    parser.add_argument("--apk", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cells", help="原选角表的零起始格编号，逗号分隔。省略时包含全部角色")
    parser.add_argument("--legacy-motif", help="单独输出此游戏内主题及其直接资源")
    parser.add_argument("--base-overlay", type=Path, help="生成主题层时跳过与此基础层相同的文件")
    parser.add_argument("--font-fix", type=Path, help="修正指定 TrueType 字体的准备指令栈")
    args = parser.parse_args()
    try:
        if args.font_fix:
            create_font_fix(args.font_fix, args.output)
        elif not args.game or (not args.apk and not args.legacy_motif):
            parser.error("生成游戏覆盖层需要 --game，生成角色覆盖层还需要 --apk")
        elif args.legacy_motif:
            create_legacy_overlay(args.game, args.output, args.legacy_motif, args.base_overlay)
        else:
            cells = [int(value) for value in args.cells.split(",")] if args.cells else None
            create_overlay(args.game, args.apk, args.output, cells)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"资源生成失败 {error}\n")


if __name__ == "__main__":
    main()
