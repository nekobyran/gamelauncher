import hashlib, json, pathlib, re, sys, zipfile
apk, abi, start, runtime_profile, template_mode, zstd_path = sys.argv[1:7]
previous_manifest_path = sys.argv[7] if len(sys.argv) > 7 else None
template_mode = template_mode == 'true'

def validate_selected_authority(z, names, selected_paths, label, source_size=False):
    authority_name = 'assets/offline-runtime-authority.json'
    if authority_name not in names:
        raise SystemExit(label + ' selected runtime authority is missing')
    authority = json.loads(z.read(authority_name))
    artifacts = authority.get('artifacts', [])
    authority_paths = {artifact.get('assetPath') for artifact in artifacts}
    source_paths = set(authority.get('sourceArtifactPaths', []))
    if (authority.get('schema') != 'gamelaucher.offline-runtime-authority-selected-subset/v1'
            or authority.get('schemaVersion') != 1
            or authority.get('result') != 'pass'
            or authority.get('selectionMode') != 'explicit-allow-list'
            or (not source_size and not re.fullmatch(r'[A-Fa-f0-9]{64}', authority.get('sourceAuthoritySha256', '')))
            or (source_size and authority.get('verification') != 'source-and-size')
            or authority.get('sourceArtifactCount') != len(source_paths)
            or authority.get('artifactCount') != len(artifacts)
            or authority_paths != selected_paths
            or not authority_paths.issubset(source_paths)):
        raise SystemExit(label + ' selected runtime authority contract mismatch')
    staged_source_paths = {path for path in source_paths if f'assets/{path}' in names}
    if staged_source_paths != authority_paths:
        missing = sorted(authority_paths - staged_source_paths)
        extra = sorted(staged_source_paths - authority_paths)
        raise SystemExit(label + ' staged authority subset mismatch; missing=' + repr(missing) + '; extra=' + repr(extra))
    total = 0
    for artifact in artifacts:
        path = artifact['assetPath']
        entry_name = f'assets/{path}'
        info = z.getinfo(entry_name)
        if info.file_size != artifact.get('sizeBytes'):
            raise SystemExit(label + ' authority size mismatch: ' + path)
        if source_size:
            if not artifact.get('source'):
                raise SystemExit(label + ' authority source missing: ' + path)
        else:
            digest = hashlib.sha256()
            with z.open(info) as stream:
                for chunk in iter(lambda: stream.read(1024 * 1024), b''):
                    digest.update(chunk)
            if digest.hexdigest().lower() != str(artifact.get('sha256', '')).lower():
                raise SystemExit(label + ' authority hash mismatch: ' + path)
        total += info.file_size
    if authority.get('totalBytes') != total:
        raise SystemExit(label + ' authority totalBytes mismatch')

with zipfile.ZipFile(apk) as z:
    raw_names = z.namelist()
    names = set(raw_names)
    if len(raw_names) != len(names):
        duplicate_names = sorted({name for name in raw_names if raw_names.count(name) > 1})
        raise SystemExit('duplicate ZIP entry: ' + ', '.join(duplicate_names[:5]))
    manifest_name = 'assets/gamelaucher_packed_game/manifest.json'
    if manifest_name not in names:
        raise SystemExit('packed manifest missing')
    if previous_manifest_path:
        previous_name = 'assets/gamelaucher_packed_game/previous-manifest.json'
        if previous_name not in names or z.read(previous_name) != pathlib.Path(previous_manifest_path).read_bytes():
            raise SystemExit('previous game manifest missing or its bytes changed')
    manifest = json.loads(z.read(manifest_name))
    package_format = manifest.get('packageFormat')
    if package_format not in (2, 3) or manifest['runtime']['androidAbi'] != abi:
        raise SystemExit('packed manifest identity mismatch')
    runtime = manifest['runtime']
    prefix = 'assets/gamelaucher_packed_game/game/'
    game_entries = [i for i in z.infolist() if i.filename.startswith(prefix) and not i.is_dir()]
    declared_entries = {}
    for expected in manifest.get('files', []):
        path = expected.get('path')
        if not isinstance(path, str) or not path:
            raise SystemExit('packed manifest contains an empty game path')
        if path in declared_entries:
            raise SystemExit('packed manifest declares a duplicate game path: ' + path)
        declared_entries[path] = expected
    alias_entries = {
        path: expected for path, expected in declared_entries.items()
        if expected.get('aliasOf')
    }
    if package_format == 3 and not alias_entries:
        raise SystemExit('packageFormat 3 requires at least one alias entry')
    if package_format == 2 and alias_entries:
        raise SystemExit('packageFormat 2 must not contain alias entries')
    expected_paths = {
        path for path, expected in declared_entries.items()
        if not expected.get('aliasOf')
    }
    for alias_path, alias_entry in alias_entries.items():
        canonical_path = alias_entry.get('aliasOf')
        if not isinstance(canonical_path, str) or canonical_path not in expected_paths:
            raise SystemExit('alias points outside canonical files: ' + alias_path)
        if alias_path == canonical_path:
            raise SystemExit('alias must not point to itself: ' + alias_path)
        canonical_entry = declared_entries[canonical_path]
        allowed_alias_suffixes = ('.sff', '.snd', '.png')
        if (not alias_path.lower().endswith(allowed_alias_suffixes)
                or not canonical_path.lower().endswith(allowed_alias_suffixes)):
            raise SystemExit('alias entries must use .sff/.snd/.png: ' + alias_path)
        if (alias_entry.get('sizeBytes') != canonical_entry.get('sizeBytes')
                or str(alias_entry.get('sha256', '')).lower() != str(canonical_entry.get('sha256', '')).lower()):
            raise SystemExit('alias integrity metadata mismatch: ' + alias_path)
    declared_total_size = sum(expected['sizeBytes'] for expected in declared_entries.values())
    if manifest.get('totalSizeBytes') != declared_total_size:
        raise SystemExit('manifest totalSizeBytes does not match declared files')
    info_by_path = {}
    for info in game_entries:
        decoded_path = info.filename[len(prefix):]
        canonical_path = canonicalize_against_expected(decoded_path, expected_paths)
        if canonical_path in info_by_path:
            raise SystemExit('duplicate canonical game asset path: ' + canonical_path)
        info_by_path[canonical_path] = info
    actual_paths = set(info_by_path)
    if actual_paths != expected_paths:
        missing = sorted(expected_paths - actual_paths)
        extra = sorted(actual_paths - expected_paths)
        raise SystemExit(f'game asset set mismatch: missing={missing[:5]!r} extra={extra[:5]!r}')
    packaged_alias_paths = sorted(set(alias_entries).intersection(actual_paths))
    if packaged_alias_paths:
        raise SystemExit('alias paths must not have APK ZIP entries: ' + ', '.join(packaged_alias_paths[:5]))
    unflagged_unicode = [
        path for path, info in info_by_path.items()
        if any(ord(character) > 0x7f for character in path)
        and not info.flag_bits & 0x0800
    ]
    if unflagged_unicode:
        raise SystemExit('unicode game assets lack the ZIP UTF-8 flag: ' + ', '.join(unflagged_unicode[:5]))
    if not template_mode and start not in actual_paths:
        raise SystemExit('start EXE asset missing')
    if template_mode and (game_entries or expected_paths or alias_entries or manifest.get('totalSizeBytes') != 0):
        raise SystemExit('generic template must contain no game payload')
    compression = manifest.get('gameAssetCompression')
    if not isinstance(compression, dict) or compression.get('schema') != 'gamelaucher.game-asset-compression/v1':
        raise SystemExit('game asset compression contract is missing or invalid')
    compression_policy = compression.get('policy')
    if compression_policy not in ('Stored', 'Deflate'):
        raise SystemExit('unsupported game asset compression policy: ' + repr(compression_policy))
    dex_entries = [i for i in z.infolist() if re.fullmatch(r'classes(?:[1-9][0-9]*)?\.dex', i.filename)]
    if compression_policy == 'Deflate' and any(i.compress_type != zipfile.ZIP_DEFLATED for i in dex_entries):
        raise SystemExit('Deflate policy requires compressed APK DEX entries')
    expected_zip_method = compression.get('zipMethod')
    if expected_zip_method != ('deflate' if compression_policy == 'Deflate' else 'stored'):
        raise SystemExit('game asset compression ZIP method contract mismatch')
    store_all_entries = compression.get('storeAllEntries')
    if not isinstance(store_all_entries, bool):
        raise SystemExit('game asset compression storeAllEntries must be boolean')
    mandatory_stored_extensions = {
        str(extension).lower().lstrip('.')
        for extension in compression.get('mandatoryStoredExtensions', [])
        if str(extension).strip()
    }
    no_compress_extensions = {
        str(extension).lower().lstrip('.')
        for extension in compression.get('noCompressExtensions', [])
        if str(extension).strip()
    }
    stored_game_entries = 0
    deflated_game_entries = 0
    stored_game_bytes = 0
    deflated_uncompressed_bytes = 0
    deflated_compressed_bytes = 0
    for expected in declared_entries.values():
        if expected.get('aliasOf'):
            continue
        relative_path = expected['path']
        info = info_by_path[relative_path]
        extension = pathlib.PurePosixPath(relative_path).suffix.lower().lstrip('.')
        if compression_policy == 'Stored':
            must_store = store_all_entries or (extension in no_compress_extensions)
            if must_store and info.compress_type != zipfile.ZIP_STORED:
                raise SystemExit('stored game asset uses a compressed ZIP method: ' + relative_path)
            if not must_store and info.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
                raise SystemExit('game asset uses an unsupported ZIP method: ' + relative_path)
        elif extension in mandatory_stored_extensions:
            if info.compress_type != zipfile.ZIP_STORED:
                raise SystemExit('mandatory stored game asset uses a compressed ZIP method: ' + relative_path)
        elif info.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            raise SystemExit('game asset uses an unsupported ZIP method: ' + relative_path)

        if info.compress_type == zipfile.ZIP_STORED:
            if info.compress_size != info.file_size:
                raise SystemExit('stored game asset size contract mismatch: ' + relative_path)
            stored_game_entries += 1
            stored_game_bytes += info.file_size
        elif info.compress_type == zipfile.ZIP_DEFLATED:
            if info.file_size > 0 and info.compress_size == 0:
                raise SystemExit('deflated game asset has no compressed data: ' + relative_path)
            deflated_game_entries += 1
            deflated_uncompressed_bytes += info.file_size
            deflated_compressed_bytes += info.compress_size
    for expected in declared_entries.values():
        if expected.get('aliasOf'):
            continue
        info = info_by_path[expected['path']]
        if info.file_size != expected['sizeBytes']:
            raise SystemExit('game asset size mismatch: ' + expected['path'])
        digest = hashlib.sha256()
        with z.open(info) as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b''):
                digest.update(chunk)
        if digest.hexdigest() != expected['sha256']:
            raise SystemExit('game asset SHA-256 mismatch: ' + expected['path'])
    native_abis = sorted({n.split('/')[1] for n in names if n.startswith('lib/') and n.count('/') >= 2})
    if native_abis != [abi]:
        raise SystemExit(f'ABI set mismatch: {native_abis!r}')
    if abi == 'arm64-v8a' and any(n.endswith('/libopenxr_loader.so') for n in names):
        raise SystemExit('non-XR Modern ARM64 direct APK contains OpenXR native payload')
    if (abi == 'arm64-v8a'
            and runtime.get('containerVariant') == 'glibc'
            and 'lib/arm64-v8a/libgamenative_glibc_loader.so' not in names):
        raise SystemExit('Modern ARM64 glibc direct APK is missing its executable native loader')
    pulseaudio_native_libraries = [
        'libpulse.so',
        'libpulseaudio.so',
        'libpulsecommon-13.0.so',
        'libpulsecore-13.0.so',
    ]
    if runtime.get('audioDriver') == 'pulseaudio':
        for library in pulseaudio_native_libraries:
            entry_name = f'lib/{abi}/{library}'
            if entry_name not in names:
                raise SystemExit('PulseAudio direct APK JNI entry missing: ' + entry_name)
    else:
        for library in pulseaudio_native_libraries:
            entry_name = f'lib/{abi}/{library}'
            if entry_name in names:
                raise SystemExit('non-PulseAudio direct APK contains PulseAudio JNI library: ' + entry_name)
    legacy_native_libraries = [
        'libbox86.so',
        'libXau.so',
        'libXdmcp.so',
        'libxcb.so',
        'libX11.so',
        'libXext.so',
        'libfreetype.so',
        'libextras.so',
        'libevshim.so',
        'libgpuimage.so',
        'libwinlator.so',
        'libvirglrenderer.so',
        'libxconnectorpatch.so',
    ]
    if runtime.get('graphicsDriver') == 'virgl':
        if runtime.get('displayRenderer') != 'gl':
            raise SystemExit('legacy virgl requires displayRenderer=gl')
        legacy_native_libraries += ['libGL.so', 'libglapi.so']
        forbidden_legacy_native_libraries = ['libvulkan_renderer.so']
    elif runtime.get('displayRenderer') == 'vulkan':
        legacy_native_libraries.append('libvulkan_renderer.so')
        forbidden_legacy_native_libraries = ['libGL.so', 'libglapi.so']
    else:
        forbidden_legacy_native_libraries = []
    if abi == 'armeabi-v7a':
        for library in legacy_native_libraries:
            entry_name = f'lib/{abi}/{library}'
            if entry_name not in names:
                raise SystemExit('legacy ARMv7 native closure entry missing: ' + entry_name)
            header = z.read(entry_name)[:20]
            if (len(header) < 20 or header[:4] != b'\x7fELF' or header[4] != 1
                    or int.from_bytes(header[18:20], 'little') != 40):
                raise SystemExit('legacy ARMv7 native closure ELF identity mismatch: ' + entry_name)
        for library in forbidden_legacy_native_libraries:
            entry_name = f'lib/{abi}/{library}'
            if entry_name in names:
                raise SystemExit('legacy ARMv7 APK contains an unselected renderer JNI library: ' + entry_name)
    required = [
        'assets/container_files_download.json',
        'assets/container_pattern_common.tzst',
        'assets/extras.tzst',
    ]
    known_components = {
        'direct3d', 'directsound', 'directinput8', 'directinput', 'directmusic',
        'directshow', 'directplay', 'xaudio', 'vcrun2010', 'wmdecoder', 'opengl',
    }
    archive_backed_components = known_components - {'directinput8', 'directinput'}
    enabled_components = []
    seen_components = set()
    raw_components = runtime.get('wincomponents', '')
    for raw_token in raw_components.split(',') if raw_components else []:
        token = raw_token.strip()
        if not token or token.count('=') != 1:
            raise SystemExit('invalid WinComponent token in packed manifest: ' + repr(raw_token))
        name, state = (part.strip() for part in token.split('=', 1))
        if name not in known_components or state not in {'0', '1'} or name in seen_components:
            raise SystemExit('invalid WinComponent contract in packed manifest: ' + token)
        seen_components.add(name)
        if state == '1':
            if name not in archive_backed_components:
                raise SystemExit('enabled WinComponent has no archive-backed payload: ' + name)
            enabled_components.append(name)
    required += [f'assets/wincomponents/{name}.tzst' for name in enabled_components]
    if runtime.get('audioDriver') == 'pulseaudio':
        required.append('assets/pulseaudio-gamenative-x86_64-20260827.tzst' if abi == 'x86_64' else 'assets/pulseaudio-gamenative-20260612.tzst')
    if abi == 'arm64-v8a':
        if runtime.get('runtimeDelivery') != 'bundled' or not runtime.get('wow64Mode'):
            raise SystemExit('ARM64 direct runtime must be bundled WoW64')
        container_variant = runtime.get('containerVariant')
        if container_variant == 'glibc':
            expected_box64_version = '0.3.6'
            expected_box64_asset = 'assets/box86_64/box64-0.3.6.tzst'
            expected_imagefs_asset = 'assets/imagefs_gamenative.txz'
        elif container_variant == 'bionic':
            expected_box64_version = '0.4.3'
            expected_box64_asset = 'assets/box86_64/box64-0.4.3-bionic.tzst'
            expected_imagefs_asset = 'assets/imagefs_bionic.txz'
        else:
            raise SystemExit('unsupported ARM64 container variant: ' + repr(container_variant))
        expected_wine = 'wine-9.2-x86_64' if container_variant == 'glibc' else 'proton-10.0-gamelauncher-modern-x86_64'
        if runtime.get('emulator') == 'Box64' and runtime.get('wineVersion') == expected_wine:
            if runtime.get('box64Version') != expected_box64_version:
                raise SystemExit('ARM64 Box64 manifest version mismatch: ' + repr(runtime.get('box64Version')))
            box64_assets = sorted(
                name for name in names
                if name.startswith('assets/box86_64/box64-') and name.endswith('.tzst')
            )
            if box64_assets != [expected_box64_asset]:
                raise SystemExit('ARM64 APK must contain exactly the locked Box64 asset: ' + ', '.join(box64_assets))
            required.append(expected_box64_asset)
            if container_variant == 'bionic':
                required += [
                    'assets/x86_64_input_dlls.tzst',
                    'assets/proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst',
                    'assets/proton-10.0-gamelauncher-modern-x86_64.txz',
                ]
            else:
                required.append('assets/container_pattern_gamenative.tzst')
        else:
            raise SystemExit('unsupported ARM64 direct translator/Wine pair')
        selected_authority_paths = {
            'container_files_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst',
            expected_imagefs_asset.removeprefix('assets/'),
            'box64_env_vars.json',
            expected_box64_asset.removeprefix('assets/'),
        }
        if container_variant == 'bionic':
            selected_authority_paths.update({
                'x86_64_input_dlls.tzst',
                'proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst',
                'proton-10.0-gamelauncher-modern-x86_64.txz',
            })
        else:
            selected_authority_paths.add('container_pattern_gamenative.tzst')
            forbidden_proton = {
                'assets/x86_64_input_dlls.tzst',
                'assets/proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst',
                'assets/proton-10.0-gamelauncher-modern-x86_64.txz',
            }
            if names.intersection(forbidden_proton):
                raise SystemExit('Modern glibc ARM64 APK contains bionic Proton assets')
        graphics_driver = runtime.get('graphicsDriver')
        if graphics_driver == 'virgl':
            if (container_variant != 'glibc'
                    or runtime.get('displayRenderer') != 'gl'
                    or runtime.get('dxwrapper') not in {'builtin', 'wined3d'}
                    or runtime.get('graphicsDriverVersion') not in {'', '23.1.9'}):
                raise SystemExit('Modern ARM64 VirGL requires glibc + GL + WineD3D/builtin + 23.1.9')
            required += [
                'assets/graphics_driver/virgl-23.1.9-arm64.tzst',
                'assets/graphics_driver/virgl-23.1.9-arm64-provenance.json',
                'assets/licenses/Mesa-23.1.9-license.rst',
            ]
            selected_authority_paths.update({
                'graphics_driver_download.json',
                'graphics_driver/virgl-23.1.9-arm64.tzst',
                'graphics_driver/virgl-23.1.9-arm64-provenance.json',
                'licenses/Mesa-23.1.9-license.rst',
            })
            forbidden = [
                'assets/graphics_driver/wrapper-v2.tzst',
                'assets/graphics_driver/wrapper-leegao.tzst',
                'assets/graphics_driver/extra_libs.tzst',
                'assets/graphics_driver/zink_dlls.tzst',
            ]
            if any(path in names for path in forbidden):
                raise SystemExit('Modern ARM64 VirGL APK contains unselected Wrapper/Zink assets')
        elif graphics_driver in {'Wrapper-v2', 'Wrapper-leegao'}:
            if container_variant != 'bionic':
                raise SystemExit('Modern ARM64 Wrapper/Zink requires the bionic container')
            wrapper_assets = {
                'Wrapper-v2': 'assets/graphics_driver/wrapper-v2.tzst',
                'Wrapper-leegao': 'assets/graphics_driver/wrapper-leegao.tzst',
            }
            selected_wrapper_asset = wrapper_assets[graphics_driver]
            required += [
                selected_wrapper_asset,
                'assets/graphics_driver/extra_libs.tzst',
                'assets/graphics_driver/zink_dlls.tzst',
            ]
            selected_authority_paths.update({
                'graphics_driver_download.json',
                selected_wrapper_asset[len('assets/'):],
                'graphics_driver/extra_libs.tzst',
                'graphics_driver/zink_dlls.tzst',
            })
            unselected_wrapper_assets = set(wrapper_assets.values()) - {selected_wrapper_asset}
            if names.intersection(unselected_wrapper_assets):
                raise SystemExit('Modern ARM64 APK contains an unselected Wrapper payload')
        else:
            raise SystemExit('unsupported Modern ARM64 graphics driver: ' + repr(graphics_driver))
        required += [expected_imagefs_asset, 'assets/offline-runtime-authority.json']
        if runtime.get('dxwrapper') == 'dxvk':
            required += [
                'assets/dxwrapper/dxvk-2.7.1.tzst',
                'assets/dxwrapper/d8vk-1.0.tzst',
            ]
            selected_authority_paths.update({
                'dxwrapper_download.json',
                'dxwrapper/dxvk-2.7.1.tzst',
                'dxwrapper/d8vk-1.0.tzst',
            })
        elif runtime.get('dxwrapper') not in {'builtin', 'wined3d'}:
            raise SystemExit('unsupported slim ARM64 DX wrapper: ' + repr(runtime.get('dxwrapper')))
        if runtime.get('audioDriver') == 'pulseaudio':
            selected_authority_paths.add('pulseaudio-gamenative-20260612.tzst')
        if enabled_components:
            selected_authority_paths.add('wincomponents_download.json')
            selected_authority_paths.update(
                f'wincomponents/{component}.tzst' for component in enabled_components
            )
        validate_selected_authority(z, names, selected_authority_paths, 'Modern ARM64')
    elif abi == 'x86_64':
        if (runtime.get('runtimeDelivery') != 'bundled' or not runtime.get('wow64Mode')
                or runtime.get('containerVariant') != 'bionic' or runtime.get('emulator') != 'Native'
                or runtime.get('wineVersion') != 'proton-10.0-4-x86_64-1'
                or runtime.get('graphicsDriver') != 'System' or runtime.get('displayRenderer') != 'vulkan'):
            raise SystemExit('x86_64 native runtime contract mismatch')
        selected_authority_paths = {
            'container_files_download.json', 'common_dlls.json', 'gpu_cards.json',
            'wine_debug_channels.json', 'wine_startmenu.json', 'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst', 'imagefs_bionic.txz', 'bionic-libs-x86_64-20261110.tzst',
            'vulkan-x86_64-20261110.tzst', 'x86_64_input_dlls.tzst',
            'proton-10.0-4-x86_64-1.txz',
        }
        if runtime.get('audioDriver') == 'pulseaudio':
            selected_authority_paths.add('pulseaudio-gamenative-x86_64-20260827.tzst')
        if runtime.get('dxwrapper') == 'dxvk':
            selected_authority_paths.update({'dxwrapper_download.json', 'dxwrapper/dxvk-2.7.1.tzst', 'dxwrapper/d8vk-1.0.tzst'})
        elif runtime.get('dxwrapper') not in {'builtin', 'wined3d'}:
            raise SystemExit('x86_64 unsupported DirectX wrapper')
        if enabled_components:
            selected_authority_paths.add('wincomponents_download.json')
            selected_authority_paths.update(f'wincomponents/{component}.tzst' for component in enabled_components)
        required.extend('assets/' + path for path in selected_authority_paths)
        required.append('assets/offline-runtime-authority.json')
        for library in ('libwinlator.so', 'libwinlator_11.so', 'libvulkan_renderer.so', 'libvirglrenderer.so',
                        'libexec-redirect.so', 'libgamelaucher-wine-locale.so', 'libextras.so', 'libandroid-shmem.so', 'libandroid-sysvshm.so',
                        'libevshim.so', 'libpatchelf.so', 'libxconnectorpatch.so', 'libltdl.so', 'libsndfile.so', 'libgpuimage.so', 'libasurface_renderer.so'):
            entry = f'lib/{abi}/{library}'
            if entry not in names:
                raise SystemExit('x86_64 native closure entry missing: ' + entry)
            header = z.read(entry)[:20]
            if len(header) < 20 or header[:5] != b'\x7fELF\x02' or int.from_bytes(header[18:20], 'little') != 62:
                raise SystemExit('x86_64 native closure ELF identity mismatch: ' + entry)
        validate_selected_authority(z, names, selected_authority_paths, 'modern x86_64', source_size=True)
    else:
        required += [
            'assets/box86_64/box86-0.3.9.tzst',
            'assets/wine/wine-9.2-x86.txz',
            'assets/licenses/ARMv7-Audio-XRandR-Closure-Licenses.txt',
        ]
        selected_authority_paths = {
            'container_files_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst',
            'imagefs_gamenative.txz',
            'imagefs_patches_gamenative.tzst',
            'wine/wine-9.2-x86.txz',
                        'container_pattern_gamenative_win32.tzst',
            'x86_64_input_dlls.tzst',
            'box86_env_vars.json',
            'box86_64/box86-0.3.9.tzst',
            'licenses/ARMv7-Audio-XRandR-Closure-Licenses.txt',
        }
        if runtime.get('graphicsDriver') == 'virgl':
            if runtime.get('displayRenderer') != 'gl':
                raise SystemExit('legacy virgl requires displayRenderer=gl')
            if runtime.get('graphicsDriverVersion') not in {'', '23.1.9'}:
                raise SystemExit('legacy virgl requires the verified 23.1.9 asset')
            required += [
                'assets/graphics_driver/virgl-23.1.9.tzst',
                'assets/graphics_driver/virgl-23.1.9-provenance.json',
                'assets/licenses/Mesa-23.1.9-license.rst',
            ]
            selected_authority_paths.update({
                'graphics_driver_download.json',
                'graphics_driver/virgl-23.1.9.tzst',
                'graphics_driver/virgl-23.1.9-provenance.json',
                'licenses/Mesa-23.1.9-license.rst',
            })
        elif runtime.get('graphicsDriver') == 'system-vulkan':
            if runtime.get('displayRenderer') != 'vulkan':
                raise SystemExit('legacy system-vulkan requires displayRenderer=vulkan')
            dxwrapper = runtime.get('dxwrapper')
            if dxwrapper not in {'dxvk', 'vkd3d'}:
                raise SystemExit('legacy system-vulkan requires dxwrapper=dxvk or vkd3d')
            versions = re.findall(r'(?:^|,)version=([^,]+)', runtime.get('dxwrapperConfig', ''))
            if len(versions) != 1 or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]{0,63}', versions[0]):
                raise SystemExit('legacy system-vulkan DXVK companion version contract mismatch')
            selected_dxvk = f'assets/dxwrapper/dxvk-{versions[0]}.tzst'
            expected_wrappers = [selected_dxvk]
            required.append(selected_dxvk)
            selected_authority_paths.add(selected_dxvk.removeprefix('assets/'))
            if dxwrapper == 'vkd3d':
                vkd3d_versions = re.findall(r'(?:^|,)vkd3dVersion=([^,]+)', runtime.get('dxwrapperConfig', ''))
                if len(vkd3d_versions) != 1 or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]{0,63}', vkd3d_versions[0]):
                    raise SystemExit('legacy system-vulkan VKD3D version contract mismatch')
                selected_vkd3d = f'assets/dxwrapper/vkd3d-{vkd3d_versions[0]}.tzst'
                expected_wrappers.append(selected_vkd3d)
                required.append(selected_vkd3d)
                selected_authority_paths.add(selected_vkd3d.removeprefix('assets/'))
            packaged_wrappers = sorted(
                name for name in names
                if name.startswith('assets/dxwrapper/') and name.endswith('.tzst')
            )
            if packaged_wrappers != sorted(expected_wrappers):
                raise SystemExit('system-vulkan APK wrapper archive mismatch: ' + ', '.join(packaged_wrappers))
            graphics_archives = sorted(
                name for name in names
                if name.startswith('assets/graphics_driver/') and name.endswith('.tzst')
            )
            if graphics_archives:
                raise SystemExit('system-vulkan APK contains graphics-driver archives: ' + ', '.join(graphics_archives))
            selected_authority_paths.add('dxwrapper_download.json')
        else:
            raise SystemExit('unsupported legacy ARMv7 graphics driver: ' + repr(runtime.get('graphicsDriver')))
        if runtime.get('audioDriver') == 'pulseaudio':
            selected_authority_paths.add('pulseaudio-gamenative-20260612.tzst')
        if enabled_components:
            selected_authority_paths.add('wincomponents_download.json')
            selected_authority_paths.update(
                f'wincomponents/{component}.tzst' for component in enabled_components
            )
        required.append('assets/offline-runtime-authority.json')
        validate_selected_authority(z, names, selected_authority_paths, 'legacy ARMv7')
    missing = [n for n in required if n not in names]
    if missing:
        raise SystemExit('runtime chain assets missing: ' + ', '.join(missing))
    if abi == 'armeabi-v7a':
        import io, struct, subprocess, tarfile
        wine_archive = z.read('assets/wine/wine-9.2-x86.txz')
        with tarfile.open(fileobj=io.BytesIO(wine_archive), mode='r:xz') as wine_tar:
            required_wine32_entries = (
                'wine-9.2-x86/bin/wine',
                'wine-9.2-x86/bin/wineserver',
                'wine-9.2-x86/lib/wine/i386-unix/ntdll.so',
                'wine-9.2-x86/share/wine/wine.inf',
                'wine-9.2-x86/share/wine/nls/c_1252.nls',
                'wine-9.2-x86/share/wine/nls/l_intl.nls',
                'wine-9.2-x86/share/wine/nls/locale.nls',
            )
            members = {member.name: member for member in wine_tar.getmembers()}
            for entry in required_wine32_entries:
                member = members.get(entry)
                if member is None or not member.isfile() or member.size <= 0:
                    raise SystemExit('Wine32 archive entry missing or empty: ' + entry)
            for entry in ('wine-9.2-x86/bin/wine', 'wine-9.2-x86/lib/wine/i386-unix/ntdll.so'):
                stream = wine_tar.extractfile(entry)
                if stream is None:
                    raise SystemExit('Wine32 archive entry missing: ' + entry)
                header = stream.read(20)
                machine = int.from_bytes(header[18:20], 'little')
                if header[:4] != b'\x7fELF' or header[4] != 1 or machine != 3:
                    raise SystemExit('Wine32 guest ELF identity mismatch: ' + entry)
            for entry, marker in (
                    ('wine-9.2-x86/bin/wineserver', b'GAMELAUNCHER_WINE_NLS_DIR'),
                    ('wine-9.2-x86/lib/wine/i386-unix/ntdll.so', b'GAMELAUNCHER_WINE_DATA_DIR')):
                stream = wine_tar.extractfile(entry)
                if stream is None or marker not in stream.read():
                    raise SystemExit('Wine32 runtime-path marker missing: ' + entry + ' -> ' + marker.decode('ascii'))
                pattern_archive = z.read('assets/container_pattern_gamenative_win32.tzst')
        process = subprocess.run(
            [zstd_path, '-d', '-q', '-c'],
            input=pattern_archive,
            capture_output=True,
        )
        if process.returncode:
            error = process.stderr.decode('utf-8', errors='replace')
            raise SystemExit('Wine32 prefix archive decompression failed: ' + error[-500:])
        with tarfile.open(fileobj=io.BytesIO(process.stdout), mode='r:') as prefix_tar:
            prefix_members = {member.name.rstrip('/'): member for member in prefix_tar.getmembers()}

            def prefix_file_bytes(name):
                member = prefix_members.get(name)
                if member is None or not member.isfile():
                    raise SystemExit('Wine32 prefix entry missing or not a file: ' + name)
                stream = prefix_tar.extractfile(member)
                if stream is None:
                    raise SystemExit('Wine32 prefix entry could not be read: ' + name)
                return stream.read()

            for registry in ('system.reg', 'user.reg', 'userdef.reg'):
                text = prefix_file_bytes('.wine/' + registry).decode('utf-8-sig')
                if '#arch=win32' not in text or '#arch=win64' in text:
                    raise SystemExit('Wine32 prefix registry identity mismatch: ' + registry)
            marker = json.loads(prefix_file_bytes('.wine/.gamelaucher-win32-prefix.json').decode('utf-8-sig'))
            if marker.get('schema') != 'gamelaucher.wine32-prefix-contract/v1' or marker.get('architecture') != 'win32':
                raise SystemExit('Wine32 prefix contract marker mismatch')
            syswow64 = '.wine/drive_c/windows/syswow64'
            if any(name == syswow64 or name.startswith(syswow64 + '/') for name in prefix_members):
                raise SystemExit('Wine32 prefix unexpectedly contains syswow64')
            pe32 = 0
            system32 = '.wine/drive_c/windows/system32/'
            for name, member in prefix_members.items():
                if not name.startswith(system32) or not member.isfile():
                    continue
                stream = prefix_tar.extractfile(member)
                if stream is None:
                    raise SystemExit('Wine32 system32 entry could not be read: ' + name)
                head = stream.read(64)
                if len(head) < 64 or head[:2] != b'MZ':
                    continue
                offset = struct.unpack_from('<I', head, 0x3c)[0]
                required = offset + 26
                payload = head
                if required > len(payload):
                    payload += stream.read(required - len(payload))
                pe = payload[offset:required]
                if len(pe) != 26 or pe[:4] != b'PE\0\0' or struct.unpack_from('<H', pe, 4)[0] != 0x14c or struct.unpack_from('<H', pe, 24)[0] != 0x10b:
                    raise SystemExit('Wine32 system32 contains a non-PE32 image: ' + name)
                pe32 += 1
            if pe32 == 0:
                raise SystemExit('Wine32 system32 contains no PE32 images')
    if 'assets/gamelaucher_packed_game/launcher-owned-template.json' in names:
        template = json.loads(z.read('assets/gamelaucher_packed_game/launcher-owned-template.json'))
        expected_emulator = 'Box64' if abi == 'arm64-v8a' else 'Box86'
        expected_wine = (
            'wine-9.2-x86_64'
            if abi == 'arm64-v8a' and runtime.get('containerVariant') == 'glibc'
            else ('proton-10.0-gamelauncher-modern-x86_64' if abi == 'arm64-v8a' else 'wine-9.2-x86')
        )
        expected_modern_kind = (
            'Box64X86_64Glibc'
            if abi == 'arm64-v8a' and runtime.get('containerVariant') == 'glibc'
            else ('Box64X86_64' if abi == 'arm64-v8a' else 'not-applicable')
        )
        if (template.get('schema') != 'gamelaucher.launcher-owned-windows-template/v1'
                or template.get('androidAbi') != abi
                or template.get('runtimeDelivery') != 'bundled'
                or template.get('runtimeEmulator') != expected_emulator
                or template.get('runtimeWineVersion') != expected_wine
                or template.get('modernRuntimeKind') != expected_modern_kind):
            raise SystemExit('launcher-owned template marker mismatch')
        expected_route = (
            'modern-wrapper'
            if abi == 'arm64-v8a'
            else ('system-vulkan' if runtime.get('graphicsDriver') == 'system-vulkan' else 'virgl')
        )
        if template.get('graphicsRoute') != expected_route:
            raise SystemExit('launcher-owned template marker graphics route mismatch')
        if abi == 'armeabi-v7a':
            if (template.get('nativeClosureSchema') != 'gamelaucher.legacy-armv7-native-closure/v1'
                    or template.get('nativeClosureLibraries') != legacy_native_libraries):
                raise SystemExit('launcher-owned ARMv7 template native closure marker mismatch')
    print(json.dumps({
        'abi': abi,
        'gameEntries': len(game_entries),
        'aliasEntries': len(alias_entries),
        'nativeAbis': native_abis,
        'runtimeDelivery': manifest['runtime']['runtimeDelivery'],
        'gameAssetCompression': {
            'schema': 'gamelaucher.game-asset-compression-evidence/v1',
            'policy': compression_policy,
            'zipMethod': expected_zip_method,
            'storeAllEntries': store_all_entries,
            'storedEntries': stored_game_entries,
            'deflatedEntries': deflated_game_entries,
            'storedBytes': stored_game_bytes,
            'deflatedUncompressedBytes': deflated_uncompressed_bytes,
            'deflatedCompressedBytes': deflated_compressed_bytes,
        },
    }))
