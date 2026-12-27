"""Install separately stored selection and versus portraits in an Ikemen GO bundle.

Run with Python and Pillow, passing the prepared bundle root and the directory
containing roster.json, tiles and individual source or approved replacement images.
Existing portrait-installation paths are not
overwritten.  Apply this to a build staging directory, not a published release.
``upgrade_installed_module(root)`` rebuilds only an unmodified installed module
from its embedded sizes and tile list, without touching the SFF resources.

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
import os
from pathlib import Path
import re
import struct
import tempfile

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


LUA_MODULE_HEAD = r'''-- Ikemen GO 1.0.0 portrait renderer, using the bundled MIT-licensed API.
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

'''

LUA_MODULE_LEGACY_WRAPPER = r'''local nativeDrawPortraits = start.f_drawPortraits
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

LUA_MODULE_WRAPPER = r'''local nativeDrawPortraits = start.f_drawPortraits
-- Reuse one proxy per team slot: hide the native face layers while forwarding
-- live member fields, without copying the entry table every frame.
local hiddenSource = '__ikemen_hd_portrait_source'
local proxyMeta = {
    __index = function(proxy, key)
        if key == 'face_data' or key == 'face2_data' then return nil end
        if key == 'skipCurrent' then return true end
        -- Proxied entries are never inRandom, so the native reset stays false.
        if key == 'skipCurrentFace' or key == 'skipCurrentFace2' then return false end
        return rawget(proxy, hiddenSource)[key]
    end,
    __newindex = function() end,
}
local proxies, modified, modifiedCount = {}, {}, 0

local function drawThrough(entries, side, screen, subname, last, iconDone)
    local count = 0
    for i, entry in ipairs(entries) do
        count = i
        if not entry.inRandom and byRef[entry.ref] ~= nil then
            local proxy = proxies[i]
            if proxy == nil then
                proxy = setmetatable({}, proxyMeta)
                proxies[i] = proxy
            end
            rawset(proxy, hiddenSource, entry)
            modified[i] = proxy
        else
            modified[i] = entry
        end
    end
    for i = count + 1, modifiedCount do
        modified[i] = nil
    end
    modifiedCount = count
    return nativeDrawPortraits(modified, side, screen, subname, last, iconDone)
end

function start.f_drawPortraits(entries, side, screen, subname, last, iconDone)
    local isSelect = screen == motif.select_info and subname == 'face'
    local isVersus = screen == motif.vs_screen and subname == ''
    if not isSelect and not isVersus then
        return nativeDrawPortraits(entries, side, screen, subname, last, iconDone)
    end

    local visible = entries[isSelect and #entries or 1]
    local visibleCell = visible and not visible.inRandom and byRef[visible.ref] or nil
    if visibleCell ~= nil then
        draw(visibleCell, side, isSelect and selectBounds or versusBounds, isSelect and 1 or 2)
    end
    return drawThrough(entries, side, screen, subname, last, iconDone)
end
'''

LEGACY_LUA_MODULE = LUA_MODULE_HEAD + LUA_MODULE_LEGACY_WRAPPER
LUA_MODULE = LUA_MODULE_HEAD + LUA_MODULE_WRAPPER
_SIZE_ROW = re.compile(r"^\s*\[(\d+)\] = \{\{(\d+), (\d+)\}, \{(\d+), (\d+)\}\},$")
_SIZE_BLOCK = re.compile(r"^local portraitSize = \{\n(.*?)^\}\n", re.MULTILINE | re.DOTALL)
_TILES_ROW = re.compile(r"^local tiles = \{([^{}\n]*)\}$", re.MULTILINE)


def render_lua_module(tiles, portrait_sizes, template=LUA_MODULE):
    """Render the embedded Lua module from 95 tile ids and per-cell screen sizes."""
    if len(tiles) != PORTRAIT_COUNT or not all(type(tile) is int and tile >= 0 for tile in tiles):
        raise ValueError(f"Expected {PORTRAIT_COUNT} non-negative portrait tile indices")
    if len(portrait_sizes) != PORTRAIT_COUNT:
        raise ValueError(f"Expected portrait sizes for {PORTRAIT_COUNT} cells")
    size_lines = []
    for cell, screen_sizes in enumerate(portrait_sizes):
        if len(screen_sizes) != 2:
            raise ValueError(f"Expected two portrait sizes for cell {cell}")
        dimensions = []
        for screen_size in screen_sizes:
            width, height = screen_size
            if type(width) is not int or type(height) is not int or width <= 0 or height <= 0:
                raise ValueError(f"Invalid portrait size for cell {cell}: {screen_size!r}")
            dimensions.append(f"{{{width}, {height}}}")
        size_lines.append(f"    [{cell}] = {{{', '.join(dimensions)}}},")
    if "__SIZES__" not in template or "__TILES__" not in template:
        raise ValueError("Portrait Lua template is missing placeholders")
    return (template.replace("__SIZES__", "\n".join(size_lines))
                    .replace("__TILES__", ", ".join(map(str, tiles))))


def read_lua_module_data(text):
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    size_block = _SIZE_BLOCK.search(text)
    if size_block is None:
        raise ValueError("Portrait Lua module has no portraitSize table")
    sizes = {}
    for line in size_block.group(1).splitlines():
        row = _SIZE_ROW.match(line)
        if row is None:
            raise ValueError(f"Unexpected portraitSize row: {line!r}")
        cell = int(row.group(1))
        screen_sizes = ((int(row.group(2)), int(row.group(3))),
                        (int(row.group(4)), int(row.group(5))))
        if not 0 <= cell < PORTRAIT_COUNT or cell in sizes or any(value <= 0 for size in screen_sizes for value in size):
            raise ValueError(f"Invalid or duplicate portraitSize cell: {cell}")
        sizes[cell] = screen_sizes
    if len(sizes) != PORTRAIT_COUNT:
        raise ValueError("portraitSize table must cover all 95 cells")

    tile_rows = _TILES_ROW.findall(text)
    if len(tile_rows) != 1:
        raise ValueError("Portrait Lua module must contain exactly one tiles table")
    try:
        tiles = [int(value) for value in tile_rows[0].split(",")]
    except ValueError as error:
        raise ValueError("Invalid tiles table in portrait Lua module") from error
    if len(tiles) != PORTRAIT_COUNT or any(tile < 0 for tile in tiles):
        raise ValueError("tiles table must contain 95 non-negative tile indices")
    return tiles, [sizes[cell] for cell in range(PORTRAIT_COUNT)]


def _write_text_atomic(path, text):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(
                mode="w", encoding="utf-8", newline="\n", delete=False,
                dir=str(path.parent), prefix=f".{path.name}.", suffix=".tmp") as output:
            temporary = output.name
            output.write(text)
        os.replace(temporary, path)
    except BaseException:
        if temporary is not None:
            try:
                os.unlink(temporary)
            except FileNotFoundError:
                pass
        raise


def upgrade_installed_module(root):
    """Atomically refresh an unmodified legacy module in an existing bundle.

    Returns False when the module is already current. Refuses to replace files
    that do not match the rendered legacy template.
    """
    root = Path(root).resolve(strict=True)
    module = root / MODULE_PATH
    if not module.is_file():
        raise FileNotFoundError(f"Portrait module not found in {root}")
    existing = module.read_text(encoding="utf-8").replace("\r\n", "\n").replace("\r", "\n")
    tiles, sizes = read_lua_module_data(existing)
    updated = render_lua_module(tiles, sizes)
    if existing == updated:
        return False
    legacy = render_lua_module(tiles, sizes, template=LEGACY_LUA_MODULE)
    if existing != legacy:
        raise ValueError(f"Refusing to overwrite a modified portrait module: {module}")
    _write_text_atomic(module, updated)
    return True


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
        sizes.append(assets[tile][1])

    lua = render_lua_module(tiles, sizes)
    asset_dir.mkdir()
    for tile, (data, _) in assets.items():
        with (asset_dir / f"{tile:03d}.sff").open("xb") as output:
            output.write(data)
    with module.open("x", encoding="utf-8", newline="\n") as output:
        output.write(lua)
    print(f"Installed {len(assets)} portraits for {len(sizes)} slots")


if __name__ == "__main__":
    main()
