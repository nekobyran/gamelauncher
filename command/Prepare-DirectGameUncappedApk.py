"""Prepare or verify a metadata-only uncapped release of a direct game APK."""

import argparse
import json
import struct
from pathlib import Path
from zipfile import ZipFile


ANDROID = 'AndroidManifest.xml'
PACKED = 'assets/gamelaucher_packed_game/manifest.json'
POLICY = {'runtimeFpsLimitEnabled': False, 'runtimeFpsLimitValue': 0}


def update_android_version(blob, version, code):
    # Android ResourceTypes.h defines the XML chunk and value layouts.
    # https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/libs/androidfw/include/androidfw/ResourceTypes.h
    data = bytearray(blob)

    def u16(offset):
        return struct.unpack_from('<H', data, offset)[0]

    def u32(offset):
        return struct.unpack_from('<I', data, offset)[0]

    if u16(0) != 3 or u32(4) != len(data):
        raise ValueError('Not an Android binary XML document')
    pool = ids = None
    pos = u16(2)
    while pos < len(data):
        kind, header, size = struct.unpack_from('<HHI', data, pos)
        if not 8 <= header <= size <= len(data) - pos:
            raise ValueError('Invalid Android XML chunk')
        if kind == 1:
            pool = pos
        elif kind == 0x180:
            ids = tuple(u32(i) for i in range(pos + header, pos + size, 4))
        elif kind == 0x102:
            break
        pos += size
    if pool is None or ids is None or pos == len(data):
        raise ValueError('Android XML manifest root or string table is missing')

    ext = pos + u16(pos + 2)
    start, stride, count = struct.unpack_from('<HHH', data, ext + 8)
    if stride < 20 or ext + start + stride * count > pos + size:
        raise ValueError('Invalid Android manifest attribute table')
    attrs = {}
    for i in range(ext + start, ext + start + stride * count, stride):
        name = u32(i + 4)
        if name < len(ids) and ids[name] in (0x0101021B, 0x0101021C):
            attrs[ids[name]] = i
    code_attr = attrs.get(0x0101021B, -20) + 15
    name_attr = attrs.get(0x0101021C, -20) + 15
    if min(code_attr, name_attr) < 0 or data[code_attr] != 0x10 or data[name_attr] != 3:
        raise ValueError('Missing literal Android versionCode or versionName')
    previous = u32(code_attr + 1)
    if code <= previous:
        raise ValueError(f'New versionCode must be greater than {previous}')
    struct.pack_into('<I', data, code_attr + 1, code)

    utf8 = bool(u32(pool + 16) & 0x100)
    index = u32(name_attr + 1)
    if index >= u32(pool + 8) or u32(name_attr - 7) not in (index, 0xFFFFFFFF):
        raise ValueError('Unsupported Android versionName representation')
    offset = pool + u32(pool + 20) + u32(pool + u16(pool + 2) + 4 * index)
    if utf8:
        length = data[offset]
        if length >= 128 or data[offset + 1] != length:
            raise ValueError('Expected a short ASCII Android versionName')
        offset += 2
        width, encoding = 1, 'ascii'
    else:
        length = u16(offset)
        offset += 2
        width, encoding = 2, 'utf-16-le'
    replacement = version.encode(encoding)
    previous_name = bytes(data[offset:offset + width * length]).decode(encoding)
    if not previous_name.isascii() or not version.isascii() or len(replacement) != width * length:
        raise ValueError('New Android versionName must have the same ASCII length')
    data[offset:offset + len(replacement)] = replacement
    return data


def entries(archive):
    return {entry.filename: (entry.CRC, entry.file_size) for entry in archive.infolist()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', required=True, type=Path)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument('--patch-directory', type=Path)
    action.add_argument('--verify-apk', type=Path)
    parser.add_argument('--version', required=True)
    parser.add_argument('--code', required=True, type=int)
    args = parser.parse_args()
    with ZipFile(args.base) as source:
        binary = update_android_version(source.read(ANDROID), args.version, args.code)
        packed = json.loads(source.read(PACKED))
        packed['launcherPackageMetadata']['runtimeSettingsSnapshot'].update(POLICY)
        if args.patch_directory:
            asset = args.patch_directory / PACKED
            asset.parent.mkdir(parents=True, exist_ok=True)
            asset.write_text(json.dumps(packed, ensure_ascii=False, separators=(',', ':')), encoding='utf-8')
            (args.patch_directory / ANDROID).write_bytes(binary)
        else:
            with ZipFile(args.verify_apk) as result:
                before, after = entries(source), entries(result)
                changed = {key for key in before.keys() | after.keys() if before.get(key) != after.get(key)}
                if (changed != {ANDROID, PACKED} or result.read(ANDROID) != binary
                        or json.loads(result.read(PACKED)) != packed):
                    raise ValueError(f'Unexpected APK changes: {sorted(changed)}')
            print('Uncapped, versioned, game and runtime assets unchanged.')


if __name__ == '__main__':
    main()
