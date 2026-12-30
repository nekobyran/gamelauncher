"""Restore exact signed release files from published entries and draft-only data."""
import hashlib
import json
import lzma
from pathlib import Path
import struct
import subprocess
import sys
from zipfile import ZipFile

REPO = "nekobyran/gamelauncher"
BASE = "mustyou-rust-ui-v1.3.24"


def gh(*args):
    return subprocess.check_output(["gh", *args])


def api(path):
    return json.loads(gh("api", f"repos/{REPO}/{path}"))


def assets(release):
    draft = api(f"releases/{release['id']}")
    if not draft["draft"] or draft["tag_name"] != tag or draft["target_commitish"] != release["target"]:
        raise RuntimeError("Use only the specified draft and source revision")
    return {a["name"]: a for a in draft["assets"]}


def load_exact(asset, digest):
    if asset["state"] != "uploaded" or asset["digest"] != "sha256:" + digest:
        raise RuntimeError(f"Incorrect upload: {asset['name']}")
    data = gh("api", "-H", "Accept: application/octet-stream",
              f"repos/{REPO}/releases/assets/{asset['id']}")
    if hashlib.sha256(data).hexdigest() != digest:
        raise RuntimeError(f"Invalid transfer part: {asset['name']}")
    return data


def assemble(file, pending):
    output = Path(file["name"])
    source = output.name.replace(version, "1.3.24")
    gh("release", "download", BASE, "-R", REPO, "-p", source)
    data = lzma.decompress(b"".join(load_exact(pending[n], digest) for n, digest in file["parts"]))
    cursor = 0
    # Copy raw ZIP entry payloads, never reserialize either ZIP or APK metadata.
    with ZipFile(source) as archive, open(source, "rb") as original, output.open("xb") as dest:
        for offset, length, name in file["reused"]:
            item = archive.getinfo(name)
            if item.compress_size != length or dest.tell() > offset:
                raise RuntimeError(f"Source entry differs: {name}")
            size = offset - dest.tell()
            dest.write(data[cursor:cursor + size])
            cursor += size
            original.seek(item.header_offset + 26)
            filename, extra = struct.unpack("<HH", original.read(4))
            original.seek(item.header_offset + 30 + filename + extra)
            while length:
                buf = original.read(min(length, 4 * 1024 * 1024))
                if not buf:
                    raise EOFError(name)
                dest.write(buf)
                length -= len(buf)
        dest.write(data[cursor:])
    with output.open("rb") as handle:
        actual = hashlib.file_digest(handle, "sha256").hexdigest()
    if actual != file["sha256"] or output.stat().st_size != file["size"]:
        raise RuntimeError(f"Local release differs: {output}")
    print(f"Verified {output} ({file['size']} bytes)", flush=True)


def matches(file, asset):
    return (asset["state"] == "uploaded" and asset["size"] == file["size"]
            and asset["digest"] == "sha256:" + file["sha256"])


def transfer(release):
    pending = assets(release)
    for file in release["files"]:
        name = file["name"]
        if name not in pending:
            assemble(file, pending)
            latest = assets(release)
            if name not in latest:
                gh("release", "upload", tag, "-R", REPO, name)
            pending = assets(release)
        if not matches(file, pending[name]):
            raise RuntimeError(f"Remote asset differs: {name}")
    # Only remove this transfer's named, digest-matched temporary assets,
    # and only while all final release files are in the expected draft.
    current = assets(release)
    for file in release["files"]:
        if not matches(file, current[file["name"]]):
            raise RuntimeError("The release changed during transfer")
        for name, digest in file["parts"]:
            asset = current.get(name)
            if asset is None:
                continue
            if not name.startswith(file["name"] + ".transfer-") or asset["digest"] != "sha256:" + digest:
                raise RuntimeError("Unexpected temporary asset")
            gh("api", "-X", "DELETE", f"repos/{REPO}/releases/assets/{asset['id']}")
    print("Ready for manual publication", flush=True)


if __name__ == "__main__":
    version = sys.argv[1]
    tag = "mustyou-rust-ui-v" + version
    transfer(json.loads(Path("transfer.json").read_text(encoding="utf-8"))[version])
