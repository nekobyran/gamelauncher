"""Store identical character banks once. Ikemen resolves game-root paths after DEF-relative paths.
Lookup behavior follows github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/char.go.
"""
from collections import defaultdict
import filecmp
import json
from pathlib import Path
import re
import shutil
import sys

source, target = Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2])
banks = defaultdict(list)
for path in sorted((source / "chars").rglob("*")):
    if path.suffix.lower() in (".sff", ".snd") and path.is_file():
        banks[path.suffix.lower(), path.stat().st_size].append(path)
shared = {}
for group in banks.values():
    originals = []
    for path in sorted(group, key=lambda p: (not str(p.relative_to(source)).isascii(), len(str(p)))):
        match = next((p for p in originals if filecmp.cmp(p, path, shallow=False)), None)
        if match is None:
            originals.append(path)
        elif match.relative_to(source).as_posix().isascii():
            shared[path] = match

edited = {}
replaced = set()
pattern = re.compile(rb'(?im)^([ \t]*(?:sprite|sound)[ \t]*=[ \t]*)([^;\r\n]+)')
actors = json.loads((source / "data/mugen-ikemen-map.json").read_text(encoding="utf-8-sig"))["actors"]
for actor in actors:
    definition = source / "chars" / actor["def"]
    original = definition.read_bytes()
    def resolve_bank(m):
        filename = m[2].strip().strip(b'"').decode("utf8", errors="surrogateescape")
        path = (definition.parent / filename).resolve()
        if path not in shared:
            return m[0]
        replaced.add(path)
        return m[1] + shared[path].relative_to(source).as_posix().encode("ascii")
    updated = pattern.sub(resolve_bank, original)
    if updated != original:
        edited[definition] = updated

target.mkdir(parents=True)
for path in source.rglob("*"):
    relative = path.relative_to(source)
    dest = target / relative
    if path.is_dir():
        dest.mkdir(exist_ok=True)
    elif path not in replaced and relative.as_posix() not in (".codexmax-release", "save/stats.json"):
        if path in edited:
            dest.write_bytes(edited[path])
        else:
            shutil.copyfile(path, dest)

for actor in actors:
    definition = target / "chars" / actor["def"]
    for entry in pattern.finditer(definition.read_bytes()):
        file = entry[2].strip().strip(b'"').decode("utf8")
        if file and not any((base / file).is_file() for base in (definition.parent, target, target / "data")):
            raise FileNotFoundError(f"{definition}: {file}")
print(f"{len(actors)} actors, {len(replaced)} shared files, saved {sum(p.stat().st_size for p in replaced)} bytes")
