"""Apply a game asset overlay or signed-package revision to the native APK."""

import argparse
import json
import re
import shutil
import struct
from pathlib import Path, PurePosixPath
import zipfile


UPSTREAM_ID = 'org.ikemen_engine.ikemen_go'
UPSTREAM_LABEL = 'I.K.E.M.E.N-Go'
ANDROID = 'AndroidManifest.xml'
RESOURCES = 'resources.arsc'
ASSET_LIST = 'assets/manifest.txt'
ASSET_REVISION = 'assets/external/script/touhu_asset_revision.lua'
SAVE_CONFIG = 'assets/save/config.ini'
LIBMAIN = 'lib/arm64-v8a/libmain.so'
SIGNATURE = re.compile(r'META-INF/(?:[^/]+\.(?:RSA|DSA|EC|SF)|MANIFEST\.MF)\Z', re.I)
KEY_SECTION = re.compile(r'^(?:Keys|Joystick)_P[0-9]+\Z', re.I)
VERSION_NAME = re.compile(r'[0-9A-Za-z][0-9A-Za-z._+-]{0,63}\Z')
STORAGE_PERMISSIONS = {
    'android.permission.MANAGE_EXTERNAL_STORAGE',
    'android.permission.READ_EXTERNAL_STORAGE',
    'android.permission.WRITE_EXTERNAL_STORAGE',
}


def replace_text(data, before, after, encodings):
    for encoding in encodings:
        old, new = before.encode(encoding), after.encode(encoding)
        if len(old) != len(new):
            raise ValueError('Replacement must preserve the encoded string length')
        data = data.replace(old, new)
    return data


def android_string(data, pool, index):
    _, header = struct.unpack_from('<HH', data, pool)
    flags, start = struct.unpack_from('<II', data, pool + 16)
    position = pool + start + struct.unpack_from('<I', data, pool + header + 4 * index)[0]
    if flags & 0x100:
        def length(p):
            value = data[p]
            return (((value & 0x7F) << 8) | data[p + 1], p + 2) if value & 0x80 else (value, p + 1)
        _, position = length(position)
        count, position = length(position)
        return bytes(data[position:position + count]).decode('utf-8')
    count = struct.unpack_from('<H', data, position)[0]
    position += 2
    if count & 0x8000:
        count = ((count & 0x7FFF) << 16) | struct.unpack_from('<H', data, position)[0]
        position += 2
    return bytes(data[position:position + 2 * count]).decode('utf-16-le')


def append_android_string(data, pool, value):
    kind, header, chunk_size = struct.unpack_from('<HHI', data, pool)
    string_count, style_count, flags, strings_start, styles_start = struct.unpack_from(
        '<IIIII', data, pool + 8)
    if kind != 1 or header < 28 or style_count or styles_start:
        raise ValueError('Unsupported Android string pool layout')
    units = value.encode('utf-16-le')
    if len(units) // 2 >= 128:
        raise ValueError('Android versionName is too long for the string pool')
    if flags & 0x100:
        encoded = value.encode('utf-8')
        if len(encoded) >= 128:
            raise ValueError('Android versionName is too long for the string pool')
        string_data = bytes((len(units) // 2, len(encoded))) + encoded + b'\0'
    else:
        string_data = struct.pack('<H', len(units) // 2) + units + b'\0\0'
    # ResStringPool and the following XML chunks start on 32-bit boundaries.
    string_data += bytes((-len(string_data)) % 4)
    table_entry = pool + header + 4 * string_count
    if table_entry > pool + strings_start:
        raise ValueError('Android string pool offset table is invalid')
    old_pool_end = pool + chunk_size
    relative_offset = chunk_size - strings_start
    data[table_entry:table_entry] = struct.pack('<I', relative_offset)
    data[old_pool_end + 4:old_pool_end + 4] = string_data
    struct.pack_into('<I', data, pool + 4, chunk_size + 4 + len(string_data))
    struct.pack_into('<I', data, pool + 8, string_count + 1)
    struct.pack_into('<I', data, pool + 16, flags & ~1)
    struct.pack_into('<I', data, pool + 20, strings_start + 4)
    return string_count


def update_android_manifest(blob, keep_debuggable, scoped_storage, version_code=None, version_name=None):
    # AXML attributes are identified by their Android resource IDs.
    # https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/libs/androidfw/include/androidfw/ResourceTypes.h
    data = bytearray(blob)
    kind, offset, size = struct.unpack_from('<HHI', data)
    if kind != 3 or size != len(data):
        raise ValueError('The upstream Android manifest is not binary XML')
    ids = ()
    matches = []
    removed = []
    pool = 0
    version_offsets = []
    name_offsets = []
    while offset < size:
        kind, header, length = struct.unpack_from('<HHI', data, offset)
        if not 8 <= header <= length <= size - offset:
            raise ValueError('Invalid Android manifest chunk')
        if kind == 1:
            pool = offset
        elif kind == 0x180:
            ids = tuple(i[0] for i in struct.iter_unpack('<I', data[offset + header:offset + length]))
        elif kind == 0x102:
            ext = offset + header
            start, step, count = struct.unpack_from('<HHH', data, ext + 8)
            if step < 20 or ext + start + count * step > offset + length:
                raise ValueError('Invalid Android manifest attribute table')
            element = struct.unpack_from('<I', data, ext + 4)[0]
            for i in range(ext + start, ext + start + count * step, step):
                name = struct.unpack_from('<I', data, i + 4)[0]
                if name < len(ids) and ids[name] == 0x0101000F:
                    matches.append(i)
                if name < len(ids) and ids[name] == 0x0101021B:
                    version_offsets.append(i)
                if name < len(ids) and ids[name] == 0x0101021C:
                    name_offsets.append(i)
                if (scoped_storage and pool and name < len(ids) and ids[name] == 0x01010003
                        and data[i + 15] == 3 and android_string(data, pool, element) == 'uses-permission'):
                    value = struct.unpack_from('<I', data, i + 16)[0]
                    if android_string(data, pool, value) in STORAGE_PERMISSIONS:
                        end = offset + length
                        end_kind, end_header, end_length = struct.unpack_from('<HHI', data, end)
                        end_name = struct.unpack_from('<I', data, end + end_header + 4)[0]
                        if end_kind != 0x103 or end_name != element:
                            raise ValueError('Unexpected storage permission node structure')
                        removed.append((offset, end + end_length))
        offset += length
    if len(matches) != 1 or data[matches[0] + 15] != 0x12:
        raise ValueError('Expected one Boolean application debuggable attribute')
    struct.pack_into('<I', data, matches[0] + 16, 0xFFFFFFFF if keep_debuggable else 0)
    if version_code is not None:
        if len(version_offsets) != 1 or data[version_offsets[0] + 15] != 0x10:
            raise ValueError('Expected one integer Android versionCode')
        field = version_offsets[0] + 16
        previous = struct.unpack_from('<I', data, field)[0]
        if not previous < version_code <= 2100000000:
            raise ValueError('The new Android versionCode must be greater')
        struct.pack_into('<I', data, field, version_code)
    if version_name is not None:
        if not VERSION_NAME.fullmatch(version_name) or version_name.endswith('.'):
            raise ValueError('Android versionName must be 1-64 ASCII letters, digits, dots, underscores, plus or minus signs')
        if len(name_offsets) != 1 or not pool or data[name_offsets[0] + 15] != 3:
            raise ValueError('Expected one string Android versionName')
        attribute = name_offsets[0]
        current = android_string(data, pool, struct.unpack_from('<I', data, attribute + 16)[0])
        if current != version_name:
            string_count = struct.unpack_from('<I', data, pool + 8)[0]
            # Compiled manifests can retain both a raw and a typed value.
            if struct.unpack_from('<I', data, attribute + 8)[0] != 0xFFFFFFFF:
                struct.pack_into('<I', data, attribute + 8, string_count)
            struct.pack_into('<I', data, attribute + 16, string_count)
            before = len(data)
            append_android_string(data, pool, version_name)
            delta = len(data) - before
            removed = [(start + delta, end + delta) for start, end in removed]
    for start, end in reversed(removed):
        del data[start:end]
    struct.pack_into('<I', data, 4, len(data))
    return data


def identify_entries(archive, app_id, label, keep_debuggable, scoped_dex, version_code=None, version_name=None):
    changed = {}
    for name in (ANDROID, RESOURCES):
        data = archive.read(name)
        if UPSTREAM_ID.encode('utf-16-le') not in data:
            raise ValueError(f'Upstream application ID missing in {name}')
        data = replace_text(data, UPSTREAM_ID, app_id, ('utf-16-le',))
        if name == ANDROID:
            data = update_android_manifest(
                data, keep_debuggable, bool(scoped_dex), version_code, version_name)
        else:
            data = replace_text(data, UPSTREAM_LABEL, label, ('utf-8', 'utf-16-le'))
        changed[name] = data
    # Only manifest/resources own the Android application identity. Keep the Java
    # class and USB action namespaces so the DEX string table remains in order.
    if scoped_dex is not None:
        archive.getinfo('classes2.dex')
        changed['classes2.dex'] = scoped_dex.read_bytes()
    return changed


def collect_overlay(roots):
    result = {}
    for root in roots:
        root = root.resolve(strict=True)
        for path in sorted(root.rglob('*')):
            if not path.is_file():
                continue
            relative = path.relative_to(root).as_posix()
            if relative == 'manifest.txt' or not path.resolve().is_relative_to(root):
                raise ValueError(f'Invalid overlay entry {relative}')
            target = 'assets/' + relative
            if target.startswith('assets/save/') and target != SAVE_CONFIG:
                raise ValueError(f'Native overlays cannot replace user saves: {relative}')
            if target in result:
                raise ValueError(f'Overlay inputs overlap at {relative}')
            result[target] = path
    return result


def parse_ini(text):
    sections = {}
    current = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith((';', '#')):
            continue
        if line.startswith('[') and ']' in line:
            current = sections.setdefault(line[1:line.find(']')].strip(), {})
        elif current is not None and '=' in line:
            key, value = line.split('=', 1)
            if key.strip():
                current[key.strip()] = value.strip()
    return sections


def find_section(sections, name):
    return next((values for key, values in sections.items() if key.lower() == name.lower()), None)


def get_value(section, key):
    return next((value for name, value in section.items() if name.lower() == key.lower()), None)


def set_value(section, key, value):
    existing = next((name for name in section if name.lower() == key.lower()), None)
    if existing is None:
        section[key] = value
    else:
        del section[existing]
        section[key] = value


def merge_native_config(template_text, desktop_text):
    template = parse_ini(template_text)
    desktop = parse_ini(desktop_text)
    config = find_section(template, 'Config')
    desktop_common = find_section(desktop, 'Common')
    if config is None or desktop_common is None:
        raise ValueError('Native config and desktop config must contain Config and Common sections')
    states = get_value(desktop_common, 'States')
    if not states or 'data/preview.zss' not in {item.strip() for item in states.split(',')}:
        raise ValueError('The embedded preview needs its common state')
    set_value(config, 'Language', 'zh')
    set_value(config, 'VsScreenLoading', '1')
    common = find_section(template, 'Common')
    if common is None:
        common = {}
        template['Common'] = common
    set_value(common, 'States', states)
    for name, values in desktop.items():
        if not KEY_SECTION.fullmatch(name):
            continue
        for existing in [key for key in template if key.lower() == name.lower()]:
            del template[existing]
        template[name] = values
    lines = []
    for name, values in template.items():
        lines.append(f'[{name}]')
        lines.extend(f'{key} = {value}' for key, value in values.items())
        lines.append('')
    return '\n'.join(lines).rstrip() + '\n'


def optimized_libmain(path):
    path = path.resolve(strict=True)
    data = path.read_bytes()
    if (len(data) < 64 or data[:4] != b'\x7fELF' or data[4] != 2 or data[5] != 1
            or struct.unpack_from('<H', data, 18)[0] != 183):
        raise ValueError('Optimized libmain.so must be a little-endian ELF64 AArch64 library')
    return data


def asset_list(base, overlay):
    files = [name for name in dict.fromkeys(base.read(ASSET_LIST).decode('utf-8').splitlines())
             if name and (name.endswith('/') or 'assets/' + name in base.NameToInfo)
             and not (name.startswith('save/') and name != SAVE_CONFIG.removeprefix('assets/'))]
    indexed = set(files)
    for name in overlay:
        relative = name.removeprefix('assets/')
        if PurePosixPath(relative).as_posix() != relative or '\\' in relative or '\n' in relative:
            raise ValueError(f'Invalid asset path {relative}')
        if relative.startswith('save/') and relative != SAVE_CONFIG.removeprefix('assets/'):
            raise ValueError(f'User save cannot enter the APK asset manifest: {relative}')
        if relative not in indexed:
            files.append(relative)
            indexed.add(relative)
    return ('\n'.join(files) + '\n').encode('utf-8')


def prepare_asset_revision(args):
    if args.version_code is None:
        raise ValueError('An asset revision requires a new Android versionCode')
    overlay = collect_overlay(args.overlay)
    if not overlay or ASSET_REVISION in overlay:
        raise ValueError('Supply changed game assets without the reserved revision file')
    with zipfile.ZipFile(args.upstream, 'r') as source:
        manifest = source.read(ANDROID)
        if args.app_id.encode('utf-16-le') not in manifest:
            raise ValueError('The revision must keep the installed application ID')
        changes = {
            ANDROID: update_android_manifest(
                manifest, args.debuggable, False, args.version_code, args.version_name),
            ASSET_LIST: asset_list(source, (*overlay, ASSET_REVISION)),
            # The upstream extractor checks external/script on Android upgrades.
            ASSET_REVISION: f'return {args.version_code}\n'.encode(),
        }
        if args.libmain_so:
            source.getinfo(LIBMAIN)
            changes[LIBMAIN] = optimized_libmain(args.libmain_so)
        additions = [*changes, *overlay]
        removals = [name for name in source.namelist() if name in additions or SIGNATURE.fullmatch(name)]

    for name, data in changes.items():
        destination = args.revision_dir / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(data)
    for name, path in overlay.items():
        destination = args.revision_dir / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
    (args.revision_dir / 'entries.json').write_text(
        json.dumps({'add': additions, 'remove': removals}, ensure_ascii=False), encoding='utf-8')


def windows_resources(root):
    # The Android package owns the runtime, platform defaults and shaders.
    for folder in ('chars', 'data', 'font', 'sound', 'stages', 'video', 'external/mods'):
        for path in (root / folder).rglob('*'):
            if path.is_file() and path.name != '.keep':
                yield path
    for name in ('menu.lua', 'options.lua'):
        yield root / 'external/script' / name
    for name in ('BEEP-LICENSE.txt', 'IKEMEN-LICENCE.txt', 'SPRITE-PNG-LICENSES.txt',
                 'GO-MP3-LICENSE.txt', 'GOPHER-LUA-LICENSE.txt'):
        if (root / name).is_file():
            yield root / name


def assemble(args):
    if not args.app_id.isascii() or not re.fullmatch(r'[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)+', args.app_id):
        raise ValueError('Invalid Android application ID')
    if args.app_id == UPSTREAM_ID:
        raise ValueError('The migration needs a distinct application ID')
    overlay = collect_overlay(args.overlay)
    if not overlay:
        raise ValueError('No game assets were supplied')
    with zipfile.ZipFile(args.upstream, 'r') as source:
        changes = identify_entries(
            source, args.app_id, args.label, args.debuggable, args.scoped_dex,
            args.version_code, args.version_name)
        if args.scoped_dex:
            notice = args.scoped_dex.with_name('IKEMEN-DROID-LICENSE.txt')
            if notice.is_file():
                overlay['assets/' + notice.name] = notice
        if args.windows_resources:
            root = args.windows_resources.resolve(strict=True)
            for path in windows_resources(root):
                overlay['assets/' + path.relative_to(root).as_posix()] = path
            desktop = (root / 'save/config.ini').read_text(encoding='utf-8-sig')
            template = overlay.pop('assets/save/config.ini').read_text(encoding='utf-8-sig')
            changes[SAVE_CONFIG] = merge_native_config(template, desktop).encode('utf-8')
        if args.libmain_so:
            source.getinfo(LIBMAIN)
            changes[LIBMAIN] = optimized_libmain(args.libmain_so)
        if args.version_code is not None:
            changes[ASSET_REVISION] = f'return {args.version_code}\n'.encode()
        changes[ASSET_LIST] = asset_list(source, (*overlay, *(name for name in changes if name.startswith('assets/'))))
        with zipfile.ZipFile(args.output, 'x', allowZip64=False, compresslevel=6) as target:
            for item in source.infolist():
                name = item.filename
                if name in overlay or SIGNATURE.fullmatch(name):
                    continue
                body = changes[name] if name in changes else source.read(item)
                target.writestr(name, body, compress_type=item.compress_type)
            for name, body in changes.items():
                if name not in source.NameToInfo:
                    target.writestr(name, body, compress_type=zipfile.ZIP_DEFLATED)
            for name, path in overlay.items():
                method = (zipfile.ZIP_STORED if path.suffix.lower() in {'.ogg', '.mp3', '.webm', '.zip'}
                          else zipfile.ZIP_DEFLATED)
                target.write(path, arcname=name, compress_type=method, compresslevel=9 if args.windows_resources else 6)
    print(f'APK prepared with {len(overlay)} game assets for {args.app_id}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--upstream', type=Path, required=True)
    parser.add_argument('--overlay', type=Path, action='append', required=True)
    parser.add_argument('--windows-resources', type=Path)
    parser.add_argument('--libmain-so', type=Path)
    parser.add_argument('--app-id', required=True)
    parser.add_argument('--label', default='TouhuVore (GO)')
    parser.add_argument('--debuggable', action='store_true')
    parser.add_argument('--scoped-dex', type=Path)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument('--output', type=Path)
    action.add_argument('--revision-dir', type=Path)
    parser.add_argument('--version-code', type=int)
    parser.add_argument('--version-name')
    args = parser.parse_args()
    if args.revision_dir:
        prepare_asset_revision(args)
    else:
        assemble(args)


if __name__ == '__main__':
    main()
