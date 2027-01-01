"""Package a fresh Windows game directory with our signed GameNative format 3 runtime."""
import hashlib
import json
from pathlib import Path
import re
import runpy
import struct
import subprocess
import sys
import zipfile
import zlib

# ZIP32 offsets are unsigned. Keep ZIP64 disabled for Android.
zipfile.ZIP64_LIMIT = 0xfffffffe

tools = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'Prepare-DirectGameUncappedApk.py'))
packed = tools['PACKED']
old = 'app.gamelauncher.touhu.vore'
app = 'app.gamelauncher.touhu.wine'
title = 'touhuvore'
icons = {'res/' + name + '.png' for name in ('7G', 'E-', 'Eg', '6u', '-e', '11', 'Ji', 'Gp', 'pq', 'kM')}
entry = 'Ikemen_GO.exe'


def update_engine(previous, engine, output, version, code):
    # Keep the installed runtime, mobile asset conversions and game identity.
    with zipfile.ZipFile(previous) as src, zipfile.ZipFile(output, 'x', allowZip64=False) as dst:
        prior = src.read(packed)
        manifest = json.loads(prior)
        if manifest['startFile'] != entry:
            raise ValueError('Unexpected engine entry point')
        prefix = 'assets/' + manifest['gameAssetRoot'] + '/'
        records = {f['path']: f for f in manifest['files']}
        changes = {}
        for name in (entry, 'GO-MP3-LICENSE.txt', 'GOPHER-LUA-LICENSE.txt', 'SPRITE-PNG-LICENSES.txt'):
            body = (engine / name).read_bytes()
            changes[prefix + name] = body
            # The installed format 3 extractor requires these fields on each changed entry.
            records[name] = dict(path=name, sizeBytes=len(body), sha256=hashlib.sha256(body).hexdigest())
        manifest['files'] = [records[name] for name in sorted(records)]
        manifest['totalSizeBytes'] = sum(f['sizeBytes'] for f in manifest['files'])
        changes['AndroidManifest.xml'] = bytes(tools['update_android_version'](
            src.read('AndroidManifest.xml'), version, int(code)))
        changes['assets/gamelaucher_packed_game/previous-manifest.json'] = prior
        changes[packed] = json.dumps(manifest, ensure_ascii=False, separators=(',', ':')).encode()
        for item in src.infolist():
            name = item.filename
            if re.fullmatch(r'META-INF/(?:[^/]+\.(?:RSA|DSA|EC|SF)|MANIFEST\.MF)', name, re.I):
                continue
            data = changes.pop(name) if name in changes else src.read(item)
            dst.writestr(name, data, compress_type=item.compress_type, compresslevel=9)
        for name, body in changes.items():
            dst.writestr(name, body, compress_type=zipfile.ZIP_DEFLATED)
        print(entry, len(records), manifest['totalSizeBytes'])


if sys.argv[1] == '--engine-only':
    update_engine(*map(Path, sys.argv[2:5]), *sys.argv[5:7])
    sys.exit(0)

base, root, output, branding, box64 = map(Path, sys.argv[1:6])
if not (root / entry).is_file():
    raise FileNotFoundError(entry)

def package_identity(name, data):
    if name == 'AndroidManifest.xml':
        data = bytes(tools['update_android_version'](data, sys.argv[10], int(sys.argv[11])))
    if name in ('AndroidManifest.xml', 'resources.arsc'):
        data = data.replace(old.encode('utf-16-le'), app.encode('utf-16-le'))
        return data
    if name.endswith('.dex') and old.encode() in data:
        data = bytearray(data.replace(old.encode(), app.encode()))
        # DEX header integrity fields are mandatory after updating application paths.
        data[12:32] = hashlib.sha1(data[32:]).digest()
        struct.pack_into('<I', data, 8, zlib.adler32(data[12:]))
    return data

# Ikemen GO v1.0.0 src/sound.go opens by extension and may decode a second
# copy of looping BGM in a background goroutine. Ship seekable PCM instead.
music_ref = re.compile(rb'(?im)^([ \t]*(?:bgmusic|(?:[\w.]+\.)?bgm)[ \t]*=[ \t]*)([^;\r\n]+?\.mp3)(?=[ \t]*(?:;|\r?$))')
music = {}


def prepare_music(work):
    def convert(match):
        source = match[2].decode('utf-8').replace('\\', '/')
        track = root / source
        if not track.resolve().is_relative_to(root.resolve()) or not track.is_file():
            return match[0]
        target = track.with_suffix('.wav').relative_to(root).as_posix()
        if (root / target).exists():
            return match[0]
        if target not in music:
            pcm = work / f'bgm-{len(music)}.wav'
            subprocess.run([sys.argv[9], '-nostdin', '-v', 'error', '-i', track,
                            '-vn', '-c:a', 'pcm_s16le', pcm], check=True)
            music[target] = pcm
        return match[1] + target.encode('utf-8')

    overrides = {}
    for folder in ('data', 'stages'):
        for definition in (root / folder).rglob('*.def'):
            raw = definition.read_bytes()
            updated = music_ref.sub(convert, raw)
            if updated != raw:
                overrides[definition] = updated
    return overrides


definitions = prepare_music(output.parent)


def mobile_asset(path, rel):
    if rel == 'stages/silver.sff':
        return Path(sys.argv[8]).read_bytes()
    content = definitions[path] if path in definitions else path.read_bytes()
    if rel == 'stages/silver.def':
        content, count = re.subn(rb'(?im)^actionno\s*=\s*100[ \t]*', rb'\g<0>\r\nscalestart = 2,2', content)
        if count != 1:
            raise ValueError('Expected one full-screen background')
    if rel == 'save/config.ini':
        options = dict(TickInterpolation=0, Framerate=60,
                       GameWidth=960, GameHeight=540)
        if music and not any(root.rglob('*.flac')):
            options['BGMRAMBuffer'] = 0
        for key, value in options.items():
            pattern = rb'(?im)^(' + key.encode() + rb'[ \t]*=[ \t]*)\d+'
            content, count = re.subn(pattern, lambda m: m[1] + str(value).encode(), content)
            if count != 1:
                raise ValueError(key)
    return content


with zipfile.ZipFile(sys.argv[7]) as previous:
    prior_bytes = previous.read(packed)
    prior = json.loads(prior_bytes)

with zipfile.ZipFile(base) as src, zipfile.ZipFile(branding) as legacy, zipfile.ZipFile(output, 'x', allowZip64=False) as dst:
    manifest = json.loads(src.read(packed))
    manifest['runtime']['envVars'] = sys.argv[6]
    manifest['runtime']['screenSize'] = '960x540'
    prefix = 'assets/' + manifest['gameAssetRoot'] + '/'
    for item in src.infolist():
        name = item.filename
        if name.startswith('assets/gamelaucher_packed_game/') or re.fullmatch(r'META-INF/(?:[^/]+\.(?:RSA|DSA|EC|SF)|MANIFEST\.MF)', name, re.I):
            continue
        if name == 'lib/arm64-v8a/libbox64.so':
            data = box64.read_bytes()
        else:
            data = legacy.read(name) if name in icons else package_identity(name, src.read(item))
        dst.writestr(name, data, compress_type=item.compress_type)
    files = []
    canonical = {}
    total = 0
    assets = {p.relative_to(root).as_posix(): p for p in root.rglob('*')
              if p.is_file() and '.codexmax-release' not in p.parts}
    assets.update(music)
    for rel, path in sorted(assets.items()):
        content = mobile_asset(path, rel)
        total += len(content)
        # The bundled extractor requires a per-file digest in its manifest.
        digest = hashlib.sha256(content).hexdigest()
        record = dict(path=rel, sizeBytes=len(content), sha256=digest)
        files.append(record)
        if path.suffix.lower() in ('.sff', '.snd', '.png'):
            if digest in canonical:
                record['aliasOf'] = canonical[digest]
                continue
            canonical[digest] = rel
        stored = path.suffix.lower().lstrip('.') in manifest['gameAssetCompression']['mandatoryStoredExtensions']
        dst.writestr(prefix + rel, content, compress_type=zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED, compresslevel=9)
    identity_size = prior.get('gameIdentitySizeBytes', prior['totalSizeBytes'])
    identity = f'{app}|{title}|{entry}|{identity_size}'.encode()
    game_id = int.from_bytes(hashlib.sha256(identity).digest()[:4], 'little') & 0x7fffffff
    if prior['gameId'] != (game_id or 1) or prior['startFile'] != entry:
        raise ValueError('Different application identity')
    dst.writestr('assets/gamelaucher_packed_game/previous-manifest.json', prior_bytes, compress_type=zipfile.ZIP_DEFLATED)
    manifest.update(title=title, safeName=title, gameId=game_id or 1, startFile=entry,
                    totalSizeBytes=total, files=files, gameIdentitySizeBytes=identity_size)
    dst.writestr(packed, json.dumps(manifest, ensure_ascii=False, separators=(',', ':')).encode(), compress_type=zipfile.ZIP_DEFLATED)
    print(entry, len(files), total)
