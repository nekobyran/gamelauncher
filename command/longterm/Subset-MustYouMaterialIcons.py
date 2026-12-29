"""Subset Flutter's bundled Material Icons font to the icons used by RustUI.

Example with fonttools 4.66.1 installed:
    python command/longterm/Subset-MustYouMaterialIcons.py --flutter-root <SDK> --output support/mustyou/rustui/crates/ui-material3/assets/MaterialIcons-Subset.otf --metadata <metadata.json>

Adapted from RustUI command/longterm/subset_material_icons.py for the bundled crates.
"""

import argparse
import json
import re
from pathlib import Path

import fontTools
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--flutter-root", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--metadata", required=True, type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2] / "support/mustyou/rustui"
    source = root / "crates/ui-material3/src/icons.rs"
    mapping = re.findall(
        r"MaterialIcon::(\w+)\s*=>\s*'\\u\{([0-9a-f]+)\}',\s*//\s*([a-z0-9_]+)",
        source.read_text(encoding="utf-8"),
    )
    model = (root / "crates/ui-core/src/model.rs").read_text(encoding="utf-8")
    variants = re.search(r"pub enum MaterialIcon\s*\{([^}]+)\}", model).group(1)
    variants = [line.strip().rstrip(",") for line in variants.splitlines() if line.strip()]
    if [variant for variant, _, _ in mapping] != variants:
        raise ValueError("icon mapping must cover every MaterialIcon in order")
    names = [name for _, _, name in mapping]
    if len(set(names)) != len(names):
        raise ValueError("icon names must be distinct")
    icons = (args.flutter_root / "packages/flutter/lib/src/material/icons.dart").read_text(
        encoding="utf-8"
    )
    definitions = dict(
        re.findall(r"static const IconData\s+(\w+)\s*=\s*IconData\(\s*(0x[0-9a-fA-F]+)", icons)
    )
    codepoints = {name: int(codepoint, 16) for _, codepoint, name in mapping}
    if any(codepoint != int(definitions[name], 16) for name, codepoint in codepoints.items()):
        raise ValueError("icon codepoints must match the selected Flutter SDK")
    source_font = args.flutter_root / "bin/cache/artifacts/material_fonts/materialicons-regular.otf"
    font = TTFont(source_font, recalcTimestamp=False)
    missing = set(codepoints.values()) - set(font.getBestCmap())
    if missing:
        raise ValueError(f"font is missing requested codepoints: {sorted(missing)}")
    options = Options()
    options.recalc_timestamp = False
    subset = Subsetter(options=options)
    subset.populate(unicodes=codepoints.values())
    subset.subset(font)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.metadata.parent.mkdir(parents=True, exist_ok=True)
    font.save(args.output, reorderTables=True)
    metadata = {
        "source": str(source_font),
        "license": str(args.flutter_root / "bin/cache/artifacts/material_fonts/materialicons_license.txt"),
        "fonttools": fontTools.__version__,
        "source_size": source_font.stat().st_size,
        "subset_size": args.output.stat().st_size,
        "glyph_count": len(font.getGlyphOrder()),
        "codepoints": {name: f"U+{codepoint:04X}" for name, codepoint in codepoints.items()},
    }
    args.metadata.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(metadata, indent=2))


if __name__ == "__main__":
    main()
