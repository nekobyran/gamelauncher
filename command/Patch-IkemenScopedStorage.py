"""Adapt the official Ikemen GO v1.0.0 Android DEX to app-scoped storage.

The original Android shell is from https://github.com/Jesuszilla/ikemen-droid
and retains its original SDL/zlib licence in the upstream distribution.  This
tool modifies that shell's compiled startup code; it does not replace the SDL
classes, the asset extractor, or any native libraries.  The bytecode patterns
are specific to the official Ikemen GO v1.0.0 Android APK.
"""

import argparse
import hashlib
import struct
from pathlib import Path
from zipfile import ZipFile
import zlib


def replace_once(data, label, expected, replacement):
    expected = bytes.fromhex(expected)
    replacement = bytes.fromhex(replacement)
    if len(replacement) > len(expected) or len(replacement) % 2:
        raise ValueError(f"Invalid replacement for {label}")
    if data.count(expected) != 1:
        raise ValueError(f"Unsupported upstream DEX: {label} did not match once")
    offset = data.index(expected)
    # DEX instructions are 16-bit units.  Zero units are NOPs, so the code
    # item, branch destinations, exception tables and debug offsets stay put.
    data[offset : offset + len(expected)] = replacement.ljust(len(expected), b"\0")
    print(f"Patched {label} at 0x{offset:x}")


def scoped_storage_dex(original):
    data = bytearray(original)
    if data[:8] != b"dex\n035\0" or struct.unpack_from("<I", data, 32)[0] != len(data):
        raise ValueError("Unsupported upstream classes2.dex")

    # At the end of onCreate, use getExternalFilesDir(null).getAbsolutePath(),
    # store it in mBasePath and run the original asynchronous setupContent().
    replace_once(
        data,
        "SDLActivity.onCreate storage and extraction",
        "54a0e60060072d006e2026037a000c071a0800007230700070080c006900d200"
        "6e109e0100000a00380006006e1005030a002804701082030a000e00",
        "1200"                  # const/4 v0, 0
        "6e2019030a00"          # getExternalFilesDir(v10, v0)
        "0c00"                  # move-result-object v0
        "6e106b010000"          # File.getAbsolutePath(v0)
        "0c00"                  # move-result-object v0
        "6900d200"              # mBasePath = v0
        "701082030a00"          # setupContent(v10)
        "0e00",                 # return
    )

    # Do not add the folder picker button; keep the existing touch overlay and
    # hide timer unchanged.  The orphaned listener is never shown to the user.
    replace_once(
        data,
        "folder picker button",
        "6205e00054a6e3006e302f01650454a5e3002206cf007020dd02a6006e204c016500",
        "6205e00054a6e30000000000000054a5e3002206cf007020dd02a6006e204c016500",
    )

    # Keep the original exception-handler structure but remove the actual
    # activity launches from the now-unattached folder button's callback.
    replace_once(
        data,
        "app-specific all-files settings launch",
        "6e20660010006e2086030500280f",
        "6e2066001000000000000000280f",
    )
    replace_once(
        data,
        "all-files settings fallback launch",
        "6e20650021006e20860315002808",
        "6e20650021000000000000002808",
    )
    replace_once(
        data,
        "folder picker callback",
        "6e107003050028046e10700305000e00",
        "00000000000028040000000000000e00",
    )

    # Resume the original lifecycle after skipping its picker condition.
    replace_once(
        data,
        "onResume folder picker",
        "6f100d0002006000090013011e0034101500",
        "6f100d0002002900190013011e0034101500",
    )

    # onSDLReady must pass the exact directory setupContent just extracted to,
    # not reload an old folder selection from SharedPreferences.
    replace_once(
        data,
        "nativeOnSDLReady directory",
        "5430e60060012d006e20260313000c011a0200007230700010020c006900d200"
        "6e109e0100000a0038000d0012006e20190303000c006e106b0100000c006900d200"
        "6200d2007110480300000e00",
        "6200d200"              # v0 = mBasePath
        "711048030000"          # nativeOnSDLReady(v0)
        "0e00",                 # return
    )

    # SHA-1 and Adler-32 are required DEX header fields after any byte change.
    data[12:32] = hashlib.sha1(data[32:]).digest()
    struct.pack_into("<I", data, 8, zlib.adler32(data[12:]))
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apk", type=Path, required=True, help="Official Ikemen GO v1.0.0 APK")
    parser.add_argument("--output", type=Path, required=True, help="Destination classes2.dex")
    args = parser.parse_args()
    if args.apk.resolve() == args.output.resolve():
        raise ValueError("The output must not overwrite the upstream APK")
    with ZipFile(args.apk) as archive:
        patched = scoped_storage_dex(archive.read("classes2.dex"))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(patched)
    print(f"Wrote {args.output}")


if __name__ == "__main__":
    main()
