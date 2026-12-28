"""Append packed game assets and identify entries that Deflate enlarged."""

import contextlib
import ctypes
import json
import os
import pathlib
import sys
import zipfile


zipfile.ZIP64_LIMIT = 0xFFFFFFFE
GAME_PREFIX = "assets/gamelaucher_packed_game/game/"


class HostDeflate:
    """Raw DEFLATE via the optional host libdeflate C API (MIT, github.com/ebiggers/libdeflate)."""

    def __init__(self, library):
        self.library = library
        ptr, size = ctypes.c_void_p, ctypes.c_size_t
        library.libdeflate_alloc_compressor.argtypes = [ctypes.c_int]
        library.libdeflate_alloc_compressor.restype = ptr
        library.libdeflate_free_compressor.argtypes = [ptr]
        library.libdeflate_free_compressor.restype = None
        library.libdeflate_deflate_compress_bound.argtypes = [ptr, size]
        library.libdeflate_deflate_compress_bound.restype = size
        library.libdeflate_deflate_compress.argtypes = [ptr, ctypes.c_char_p, size, ptr, size]
        library.libdeflate_deflate_compress.restype = size
        self.handle = library.libdeflate_alloc_compressor(12)

    def compress(self, data):
        capacity = self.library.libdeflate_deflate_compress_bound(self.handle, len(data))
        output = ctypes.create_string_buffer(capacity)
        written = self.library.libdeflate_deflate_compress(self.handle, data, len(data), output, capacity)
        if not written:
            raise RuntimeError("Host libdeflate could not compress the entry within its own output bound")
        return memoryview(output).cast("B")[:written]

    def flush(self):
        return b""  # compress() emits a complete single-buffer DEFLATE stream.

    def write_file(self, archive, path, info):
        with path.open("rb") as source:
            data = source.read(info.file_size + 1)
        if len(data) != info.file_size:
            raise ValueError("Game asset changed during compression: " + info.filename)
        info.compress_type = zipfile.ZIP_DEFLATED
        with archive.open(info, "w") as entry:
            # CPython's ZIP writer owns CRC, sizes, UTF-8 flags and both headers. Supply
            # its compressor only for this entry, and write exactly one complete buffer.
            entry._compressor = self
            entry.write(data)


@contextlib.contextmanager
def host_deflate(policy):
    path = os.environ.get("GAMELAUCHER_PACKED_HOST_LIBDEFLATE")
    if policy != "Deflate" or not path:
        yield None, "not requested"
        return
    if not pathlib.Path(path).is_absolute():
        yield None, "a full path to the host library is required"
        return
    try:
        codec = HostDeflate(ctypes.CDLL(path))
    except (OSError, AttributeError) as error:
        yield None, str(error)
        return
    if not codec.handle:
        yield None, "compressor allocation unavailable"
        return
    try:
        yield codec, None
    finally:
        codec.library.libdeflate_free_compressor(codec.handle)


def local_path(value: str) -> pathlib.Path:
    path = pathlib.Path(value).absolute()
    if sys.platform == "win32":
        text = str(path)
        if not text.startswith("\\\\?\\"):
            text = ("\\\\?\\UNC\\" + text[2:]) if text.startswith("\\\\") else ("\\\\?\\" + text)
        return pathlib.Path(text)
    return path


def append_game_payload(apk, root, policy, streaming, must_store, fallback_list):
    max_mib = int(os.environ.get("GAMELAUCHER_PACKED_HOST_DEFLATE_MAX_MIB", "64"))
    if not 1 <= max_mib <= 128:
        raise ValueError("Host DEFLATE input budget must be between 1 and 128 MiB per file")
    max_input = max_mib * 1024 * 1024
    expanded = []
    expanded_raw = 0
    expanded_deflated = 0
    native_entries = 0
    native_input_bytes = 0
    streamed_entries = 0
    with host_deflate(policy) as (codec, fallback), zipfile.ZipFile(apk, "a", allowZip64=False) as archive:
        existing = set(archive.namelist())
        if streaming and any(name == GAME_PREFIX[:-1] or name.startswith(GAME_PREFIX) for name in existing):
            raise ValueError("StreamGamePayload requires a Gradle APK without embedded game payload")
        for path in sorted(p for p in root.rglob("*") if p.is_file()):
            relative = path.relative_to(root).as_posix()
            name = GAME_PREFIX + relative
            if name in existing:
                continue
            extension = path.suffix.lower().lstrip(".")
            method = zipfile.ZIP_STORED if policy == "Stored" or extension in must_store else zipfile.ZIP_DEFLATED
            buffered = zipfile.ZipInfo.from_file(path, name) if codec is not None and method == zipfile.ZIP_DEFLATED else None
            if buffered is not None and buffered.file_size <= max_input:
                codec.write_file(archive, path, buffered)
                native_entries += 1
                native_input_bytes += buffered.file_size
            else:
                archive.write(path, name, compress_type=method, compresslevel=9)
                streamed_entries += method == zipfile.ZIP_DEFLATED
            info = archive.getinfo(name)
            if method == zipfile.ZIP_DEFLATED and info.compress_size >= info.file_size:
                expanded.append(relative)
                expanded_raw += info.file_size
                expanded_deflated += info.compress_size
    fallback_list.write_text("".join(name + "\n" for name in expanded), encoding="utf-8")
    return {
        "schema": "gamelaucher.game-asset-stored-fallback/v1",
        "fallbackStoredEntries": len(expanded),
        "fallbackRawBytes": expanded_raw,
        "fallbackDeflatedBytes": expanded_deflated,
        "avoidedDeflateBytes": expanded_deflated - expanded_raw,
        "hostCompression": {
            "libdeflateLevel": 12, "libdeflateEntries": native_entries,
            "libdeflateInputBytes": native_input_bytes, "maxBufferedFileBytes": max_input,
            "streamingZlibLevel": 9, "streamingZlibEntries": streamed_entries,
            "libdeflateFallbackReason": fallback,
        },
    }


if __name__ == "__main__":
    apk, root, policy, streaming, extensions, fallback_list = sys.argv[1:7]
    result = append_game_payload(
        local_path(apk), local_path(root), policy, streaming == "true",
        {extension.lower().lstrip(".") for extension in extensions.split(",") if extension},
        local_path(fallback_list),
    )
    print(json.dumps(result))
