"""Give each roster entry a stable local edition without changing its engine ID."""
from collections import Counter
import json
from pathlib import Path
import re
import sys

root = Path(sys.argv[1])
mapping = root / "data/mugen-ikemen-map.json"
roster = json.loads(mapping.read_text(encoding="utf-8-sig"))
editions = Counter()
for actor in roster["actors"]:
    path = root / "chars" / actor["def"]
    raw = path.read_bytes()
    match = re.search(rb'(?im)^[ \t]*LifebarName[ \t]*=[ \t]*"([^"]+)"', raw)
    original = match[1].decode("utf-8")
    name, _, version = original.partition(" ")
    editions[name] += 1
    version = version.replace("版本未注明", "").strip()
    label = f"{name} 本地{editions[name]:02d}"
    if version:
        label += " " + version
    actor["label"] = label
    # Keep original encodings in comments and all gameplay fields intact.
    updated, count = re.subn(
        rb'(?im)^([ \t]*(?:DisplayName|LifebarName)[ \t]*=[ \t]*")' + re.escape(match[1]),
        lambda m: m[1] + label.encode("utf-8"), raw)
    if count != 2:
        raise ValueError(f"Expected display and lifebar names in {path}")
    path.write_bytes(updated)

mapping.write_text(json.dumps(roster, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print(f"{len(roster['actors'])} selectable editions for {len(editions)} characters")

