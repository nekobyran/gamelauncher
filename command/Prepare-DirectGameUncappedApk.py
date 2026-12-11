"""Prepare or verify a metadata-only uncapped release of a direct game APK."""

import argparse
import hashlib
import json
import runpy
import struct
from pathlib import Path, PurePosixPath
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


def game_replacements(source, packed, file_map):
    if file_map is None:
        return {}
    files = {entry['path']: entry for entry in packed['files']}
    canonical_media = {entry['aliasOf'] for entry in packed['files'] if 'aliasOf' in entry}
    updated = {}
    replacements = json.loads(file_map.read_text(encoding='utf-8-sig'))
    for relative, local in replacements.items():
        path = PurePosixPath(relative)
        if (path.is_absolute() or '..' in path.parts or '\\' in relative or ':' in relative
                or path.as_posix() != relative or relative not in files):
            raise ValueError(f'Not a canonical packed game path: {relative}')
        record = files[relative]
        if 'aliasOf' in record or relative in canonical_media:
            raise ValueError(f'Changing an aliased file requires the full game packager: {relative}')
        name = 'assets/' + packed['gameAssetRoot'] + '/' + relative
        value = Path(local).read_bytes()
        if source.read(name) == value:
            raise ValueError(f'Game file is unchanged: {relative}')
        packed['totalSizeBytes'] += len(value) - record['sizeBytes']
        record.update(sizeBytes=len(value), sha256=hashlib.sha256(value).hexdigest())
        updated[name] = value
    return updated


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', required=True, type=Path)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument('--patch-directory', type=Path)
    action.add_argument('--verify-apk', type=Path)
    parser.add_argument('--version', required=True)
    parser.add_argument('--code', required=True, type=int)
    parser.add_argument('--game-file-map', type=Path)
    parser.add_argument('--runtime-env-map', type=Path)
    args = parser.parse_args()
    with ZipFile(args.base) as source:
        binary = update_android_version(source.read(ANDROID), args.version, args.code)
        prior_metadata = source.read(PACKED)
        packed = json.loads(prior_metadata)
        packed['launcherPackageMetadata']['runtimeSettingsSnapshot'].update(POLICY)
        if args.runtime_env_map:
            env_tool = runpy.run_path(str(Path(__file__).with_name('Prepare-PackedGameRuntimeEnvironment.py')))
            requested = json.loads(args.runtime_env_map.read_text(encoding='utf-8-sig'))
            env_tool['update_runtime_environment'](packed['runtime'], requested)
        updated = game_replacements(source, packed, args.game_file_map)
        metadata = json.dumps(packed, ensure_ascii=False, separators=(',', ':')).encode('utf-8')
        if args.patch_directory:
            asset = args.patch_directory / PACKED
            asset.parent.mkdir(parents=True, exist_ok=True)
            asset.write_bytes(metadata)
            (args.patch_directory / ANDROID).write_bytes(binary)
            for name, value in updated.items():
                target = args.patch_directory / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(value)
        else:
            with ZipFile(args.verify_apk) as result:
                before, after = entries(source), entries(result)
                changed = {key for key in before.keys() | after.keys() if before.get(key) != after.get(key)}
                expected = {ANDROID, *updated}
                if prior_metadata != metadata:
                    expected.add(PACKED)
                if (changed != expected or result.read(ANDROID) != binary
                        or result.read(PACKED) != metadata
                        or any(result.read(name) != value for name, value in updated.items())):
                    raise ValueError(f'Unexpected APK changes: {sorted(changed)}')
            print(f'Uncapped, versioned, {len(updated)} specified game files changed.')


if __name__ == '__main__':
    main()
