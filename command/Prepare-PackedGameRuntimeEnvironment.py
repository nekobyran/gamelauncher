"""Prepare a packed-game manifest with explicit runtime environment assignments.

The APK is read only.  The generated manifest can be passed to the existing
packed-game APK entry replacement and signing workflow.
"""

import argparse
import json
import re
import zipfile
from pathlib import Path


MANIFEST_ENTRY = "assets/gamelaucher_packed_game/manifest.json"
NAME = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


def assignment(token):
    name, separator, value = token.partition("=")
    if not separator or not NAME.fullmatch(name):
        raise ValueError("invalid environment assignment")
    return name, value


def split_environment(value):
    """Match GameNative EnvVars: backslash escapes the following character."""
    tokens, current = [], []
    index = 0
    while index < len(value):
        char = value[index]
        if char == "\\" and index + 1 < len(value):
            current.extend((char, value[index + 1]))
            index += 2
            continue
        if char == " ":
            if current:
                tokens.append("".join(current))
                current = []
        else:
            current.append(char)
        index += 1
    if current:
        tokens.append("".join(current))
    return tokens


def environment_key(token):
    name, separator, _ = token.partition("=")
    if not separator:
        return None
    result, index = [], 0
    while index < len(name):
        if name[index] == "\\" and index + 1 < len(name):
            index += 1
        result.append(name[index])
        index += 1
    return "".join(result)


def escape_value(value):
    return value.replace("\\", "\\\\").replace(" ", "\\ ")


def update_runtime_environment(runtime, requested):
    before = runtime.get("envVars", "")
    if not isinstance(before, str):
        raise ValueError("runtime.envVars must be a string")
    preserved = [token for token in split_environment(before) if environment_key(token) not in requested]
    updated = [f"{name}={escape_value(value)}" for name, value in requested.items()]
    runtime["envVars"] = " ".join(preserved + updated)
    return len(preserved)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--set", dest="assignments", action="append", required=True)
    args = parser.parse_args()

    requested = {}
    for item in args.assignments:
        name, value = assignment(item)
        if name in requested:
            raise ValueError(f"duplicate requested environment key: {name}")
        requested[name] = value

    with zipfile.ZipFile(args.apk) as archive:
        matches = [entry for entry in archive.infolist() if entry.filename == MANIFEST_ENTRY]
        if len(matches) != 1:
            raise ValueError(f"expected one {MANIFEST_ENTRY}, found {len(matches)}")
        manifest = json.loads(archive.read(matches[0]))

    preserved_count = update_runtime_environment(manifest["runtime"], requested)

    for path in (args.output, args.report):
        path.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(manifest, stream, ensure_ascii=False, separators=(",", ":"))
        stream.write("\n")
    report = {
        "sourceApk": str(args.apk.resolve()),
        "manifestEntry": MANIFEST_ENTRY,
        "updatedKeys": list(requested),
        "preservedTokenCount": preserved_count,
    }
    with args.report.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    print(f"prepared_manifest={args.output}")
    print(f"environment_assignments={len(requested)}")


if __name__ == "__main__":
    main()
