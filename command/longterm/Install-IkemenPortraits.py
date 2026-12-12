"""Install separately stored selection and versus portraits in an Ikemen GO bundle.

Run with Python and Pillow, passing the prepared bundle root and the directory
containing roster.json, tiles and individual source or approved replacement images.
Existing portrait-installation paths are not
overwritten.  Apply this to a build staging directory, not a published release.

The SFF v2 layout follows the existing ikemen-guide-bg project and the reader in
https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/image.go
The Lua drawing interfaces are from
https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/start.lua
Ikemen GO is MIT-licensed and its complete notice is in the bundle LICENSES.txt.
Pillow is used as an installed dependency, not redistributed by this script.
"""

import argparse
from io import BytesIO
import json
from pathlib import Path
import struct

from PIL import Image


PORTRAIT_COUNT = 95
RESOURCE_DIR = "data/ikemen-hd-portraits"
MODULE_PATH = "external/mods/ikemen-hd-portraits.lua"


def normalized_def(value):
    return value.replace("\\", "/").removeprefix("./").removeprefix("chars/").lower()


def load_mapping(root):
    mapping = json.loads((root / "data/mugen-ikemen-map.json").read_text(encoding="utf-8-sig"))
    actors = mapping["actors"]
    by_cell = {}
    definitions = set()
    for actor in actors:
        cell = actor["oldCell"]
        definition = normalized_def(actor["def"])
        if type(cell) is not int or not 0 <= cell < PORTRAIT_COUNT or cell in by_cell:
            raise ValueError(f"Invalid or duplicate oldCell in mapping: {cell!r}")
        if not definition or definition in definitions:
            raise ValueError(f"Invalid or duplicate character definition: {definition!r}")
        by_cell[cell] = definition
        definitions.add(definition)
    missing = sorted(set(range(PORTRAIT_COUNT)) - by_cell.keys())
    if missing:
        raise ValueError(f"Mapping is missing oldCell values: {missing}")
    return by_cell


def build_sprite(path):
    with Image.open(path) as image:
        if image.format != "PNG":
            raise ValueError(f"Expected PNG image: {path}")
        image = image.convert("RGBA")
        bounds = image.getchannel("A").getbbox()
        if bounds is None:
            raise ValueError(f"Portrait is completely transparent: {path}")
        image = image.crop(bounds)
        # Each texture is at most twice its display bounds, prefiltered for its screen.
        payloads = []
        sizes = []
        for limit in ((664, 750), (958, 1118)):
            screen_image = image.copy()
            screen_image.thumbnail(limit, Image.Resampling.LANCZOS)
            width, height = screen_image.size
            png = BytesIO()
            screen_image.save(png, format="PNG")
            payloads.append(struct.pack("<I", width * height * 4) + png.getvalue())
            sizes.append((width, height))

    data_offset = 512 + 28 * len(payloads)
    data_size = sum(map(len, payloads))
    header = bytearray(512)
    header[:12] = b"ElecbyteSpr\x00"
    header[12:16] = bytes((0, 1, 0, 2))
    struct.pack_into("<IIIIIIII", header, 36,
                     512, len(payloads), data_offset, 0, data_offset, data_size,
                     data_offset + data_size, 0)
    sprites = bytearray()
    offset = 0
    for number, ((width, height), payload) in enumerate(zip(sizes, payloads)):
        sprites.extend(struct.pack("<HHHHhhHBBIIHH", 0, number, width, height,
                                   0, 0, 0, 12, 32, offset, len(payload), 0, 0))
        offset += len(payload)
    return bytes(header) + bytes(sprites) + b"".join(payloads), sizes


LUA_MODULE = r'''-- Ikemen GO 1.0.0 portrait renderer, using the bundled MIT-licensed API.
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/start.lua
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/script.go
-- The full upstream licence is included in LICENSES.txt at the bundle root.
local portraitSize = {
__SIZES__
}

local function normalizedDef(path)
    return path:gsub('\\', '/'):gsub('^%./', ''):gsub('^chars/', ''):lower()
end

local mapping = jsonDecode('data/mugen-ikemen-map.json')
local byDef = {}
for _, entry in ipairs(mapping.actors) do
    byDef[normalizedDef(entry.def)] = entry.oldCell
end

local byRef = {}
for _, character in ipairs(main.t_selChars) do
    if character.playable and type(character.char) == 'string' and character.char_ref ~= nil then
        local cell = byDef[normalizedDef(character.char)]
        if cell ~= nil and portraitSize[cell] ~= nil then
            byRef[character.char_ref] = cell
        end
    end
end

-- Retain a few recent portraits rather than loading all 95 into GPU memory.
local tiles = {__TILES__}
local cache, clock = {}, 0
local function portrait(cell)
    cell = tiles[cell + 1]
    clock = clock + 1
    local item = cache[cell]
    if item == nil then
        local sff = sffNew(('data/ikemen-hd-portraits/%03d.sff'):format(cell))
        local animations = {}
        for number = 0, 1 do
            local anim = animNew(sff, ('0,%d, 0,0, -1'):format(number))
            animSetLocalcoord(anim, 1280, 720)
            animSetLayerno(anim, 0)
            animUpdate(anim)
            animations[number + 1] = anim
        end
        item = {sff = sff, animations = animations}
        cache[cell] = item
        local oldest, oldestTime, count = nil, nil, 0
        for key, value in pairs(cache) do
            count = count + 1
            if key ~= cell and (oldestTime == nil or value.used < oldestTime) then
                oldest, oldestTime = key, value.used
            end
        end
        if count > 8 then cache[oldest] = nil end
    end
    item.used = clock
    return item.animations
end

local selectBounds = {{10, 55, 342, 430}, {938, 55, 1270, 430}}
local versusBounds = {{60, 30, 539, 589}, {741, 30, 1220, 589}}

local function draw(cell, side, bounds, screenIndex)
    local rect = bounds[side]
    local size = portraitSize[cell][screenIndex]
    local scale = math.min((rect[3] - rect[1]) / size[1], (rect[4] - rect[2]) / size[2])
    local width, height = size[1] * scale, size[2] * scale
    local left = rect[1] + (rect[3] - rect[1] - width) / 2
    local anim = portrait(cell)[screenIndex]
    animSetWindow(anim, rect[1], rect[2], rect[3], rect[4])
    animSetScale(anim, scale, scale)
    animSetFacing(anim, side == 1 and 1 or -1)
    animSetPos(anim, side == 1 and left or left + width, rect[4] - height)
    animDraw(anim)
end

local nativeDrawPortraits = start.f_drawPortraits
function start.f_drawPortraits(entries, side, screen, subname, last, iconDone)
    local isSelect = screen == motif.select_info and subname == 'face'
    local isVersus = screen == motif.vs_screen and subname == ''
    if not isSelect and not isVersus then
        return nativeDrawPortraits(entries, side, screen, subname, last, iconDone)
    end

    local visible = entries[isSelect and #entries or 1]
    local visibleCell = visible and not visible.inRandom and byRef[visible.ref] or nil
    local modified = {}
    for i, entry in ipairs(entries) do
        if not entry.inRandom and byRef[entry.ref] ~= nil then
            local copy = {}
            for key, value in pairs(entry) do copy[key] = value end
            copy.face_data, copy.face2_data, copy.skipCurrent = nil, nil, true
            modified[i] = copy
        else
            modified[i] = entry
        end
    end
    if visibleCell ~= nil then
        draw(visibleCell, side, isSelect and selectBounds or versusBounds, isSelect and 1 or 2)
    end
    return nativeDrawPortraits(modified, side, screen, subname, last, iconDone)
end
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle_root", type=Path)
    parser.add_argument("portraits", type=Path)
    args = parser.parse_args()
    root = args.bundle_root.resolve(strict=True)
    source = args.portraits.resolve(strict=True)

    if not (root / "Ikemen_GO.exe").is_file():
        raise FileNotFoundError(f"Ikemen_GO.exe not found in {root}")
    load_mapping(root)
    asset_dir = root / RESOURCE_DIR
    module = root / MODULE_PATH
    if asset_dir.exists() or module.exists():
        raise FileExistsError("Portrait installation paths already exist; no files were overwritten")
    if not module.parent.is_dir():
        raise FileNotFoundError(f"Missing Ikemen module directory: {module.parent}")

    tiles = json.loads((source / "roster.json").read_text(encoding="utf-8-sig"))
    if len(tiles) != PORTRAIT_COUNT or not all(tiles):
        raise ValueError("All selectable slots must have an explicit portrait")
    assets = {}
    sizes = []
    for cell in range(PORTRAIT_COUNT):
        tile = tiles[cell]
        if tile not in assets:
            image_path = source / "individual" / f"{tile:03d}.png"
            if not image_path.is_file():
                image_path = source / "tiles" / image_path.name
            assets[tile] = build_sprite(image_path)
        data, screen_sizes = assets[tile]
        dimensions = ", ".join(f"{{{width}, {height}}}" for width, height in screen_sizes)
        sizes.append(f"    [{cell}] = {{{dimensions}}},")

    lua = LUA_MODULE.replace("__SIZES__", "\n".join(sizes))
    asset_dir.mkdir()
    for tile, (data, _) in assets.items():
        with (asset_dir / f"{tile:03d}.sff").open("xb") as output:
            output.write(data)
    lua = lua.replace("__TILES__", ", ".join(map(str, tiles)))
    with module.open("x", encoding="utf-8", newline="\n") as output:
        output.write(lua)
    print(f"Installed {len(assets)} portraits for {len(sizes)} slots")


if __name__ == "__main__":
    main()
