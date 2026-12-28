//! AndroidBinaryManifestEditor and AndroidResourceTablePackageEditor, as used
//! by the Flutter exporter. Only the XML string pool, edited attributes and
//! the package name in the resource table may change. The resource ids stay put.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const POOL: u16 = 1;
const TABLE: u16 = 2;
const XML: u16 = 3;
const START: u16 = 0x102;
const PACKAGE: u16 = 0x200;
const TYPE: u16 = 0x201;
const NO_INDEX: u32 = u32::MAX;

fn word(b: &[u8], offset: usize) -> Result<u16> {
    let s = b.get(offset..offset + 2).context("Android 资源字段越界")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}
fn dword(b: &[u8], offset: usize) -> Result<u32> {
    let s = b.get(offset..offset + 4).context("Android 资源字段越界")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn put(b: &mut [u8], offset: usize, n: u32) {
    b[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
}

struct Chunk<'a> {
    kind: u16,
    offset: usize,
    header: usize,
    bytes: &'a [u8],
}

fn chunks(b: &[u8], tag: u16) -> Result<Vec<Chunk<'_>>> {
    ensure!(
        word(b, 0)? == tag && dword(b, 4)? as usize == b.len(),
        "Android 资源头或长度不匹配"
    );
    let mut pos = word(b, 2)? as usize;
    ensure!((8..=b.len()).contains(&pos), "Android 资源头长度无效");
    let mut result = Vec::new();
    while pos < b.len() {
        let kind = word(b, pos)?;
        let header = word(b, pos + 2)? as usize;
        let size = dword(b, pos + 4)? as usize;
        ensure!(
            header >= 8 && size >= header && size <= b.len() - pos,
            "Android 资源块长度无效"
        );
        result.push(Chunk {
            kind,
            header,
            offset: pos,
            bytes: &b[pos..pos + size],
        });
        pos += size;
    }
    Ok(result)
}

fn len8(b: &[u8], pos: &mut usize) -> Result<usize> {
    let first = *b.get(*pos).context("UTF-8 长度缺失")? as usize;
    *pos += 1;
    if first < 128 {
        return Ok(first);
    }
    let last = *b.get(*pos).context("UTF-8 长度不完整")? as usize;
    *pos += 1;
    Ok(((first & 127) << 8) | last)
}

fn add_len8(out: &mut Vec<u8>, len: usize) -> Result<()> {
    ensure!(len <= 32767, "Android 字符串超出 UTF-8 长度上限");
    if len >= 128 {
        out.push((len >> 8) as u8 | 128);
    }
    out.push(len as u8);
    Ok(())
}

fn decode_u16(b: &[u8]) -> Result<String> {
    let units: Vec<_> = b
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    Ok(String::from_utf16(&units)?)
}

struct Strings {
    entries: Vec<String>,
    utf8: bool,
}

impl Strings {
    fn parse(pool: &Chunk<'_>) -> Result<Self> {
        let b = pool.bytes;
        let n = dword(b, 8)? as usize;
        let utf8 = dword(b, 16)? & 0x100 != 0;
        let data = dword(b, 20)? as usize;
        ensure!(
            pool.header >= 28 && pool.header + n * 4 <= data && data <= b.len(),
            "Android 字符串池偏移无效"
        );
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let mut pos = data + dword(b, pool.header + i * 4)? as usize;
            let value = if utf8 {
                len8(b, &mut pos)?;
                let len = len8(b, &mut pos)?;
                std::str::from_utf8(b.get(pos..pos + len).context("UTF-8 字符串缺失")?)?.to_owned()
            } else {
                let mut count = word(b, pos)? as usize;
                pos += 2;
                if count & 0x8000 != 0 {
                    count = ((count & 32767) << 16) | word(b, pos)? as usize;
                    pos += 2;
                }
                decode_u16(b.get(pos..pos + count * 2).context("UTF-16 字符串缺失")?)?
            };
            entries.push(value);
        }
        Ok(Self { entries, utf8 })
    }

    fn at(&self, id: u32) -> Result<&str> {
        self.entries
            .get(id as usize)
            .map(String::as_str)
            .context("Android 字符串索引越界")
    }

    fn intern(&mut self, value: String) -> u32 {
        if let Some(i) = self.entries.iter().position(|s| s == &value) {
            return i as u32;
        }
        self.entries.push(value);
        self.entries.len() as u32 - 1
    }

    fn encode(&self, original: &Chunk<'_>) -> Result<Vec<u8>> {
        let old = original.bytes;
        let styles = dword(old, 12)? as usize;
        let old_offsets = original.header + dword(old, 8)? as usize * 4;
        let old_styles = dword(old, 24)? as usize;
        let mut b = old[..original.header].to_vec();
        b.resize(original.header + self.entries.len() * 4, 0);
        b.extend_from_slice(
            old.get(old_offsets..old_offsets + styles * 4)
                .context("字符串样式偏移无效")?,
        );
        let start = b.len();
        put(&mut b, 8, self.entries.len() as u32);
        put(&mut b, 20, start as u32);
        for (i, s) in self.entries.iter().enumerate() {
            let rel = b.len() - start;
            put(&mut b, original.header + 4 * i, rel as u32);
            let units = s.encode_utf16().count();
            if self.utf8 {
                add_len8(&mut b, units)?;
                add_len8(&mut b, s.len())?;
                b.extend_from_slice(s.as_bytes());
                b.push(0);
            } else {
                if units >= 0x8000 {
                    b.extend_from_slice(&(((units >> 16) as u16) | 0x8000).to_le_bytes());
                }
                b.extend_from_slice(&(units as u16).to_le_bytes());
                b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
                b.extend([0, 0]);
            }
        }
        b.resize(b.len().next_multiple_of(4), 0);
        if old_styles != 0 {
            let at = b.len();
            put(&mut b, 24, at as u32);
            b.extend_from_slice(old.get(old_styles..).context("字符串样式数据越界")?);
        }
        let len = b.len();
        put(&mut b, 4, len as u32);
        Ok(b)
    }
}

struct Attribute {
    element: String,
    name: String,
    value: Option<String>,
    value_type: u8,
    data: u32,
    offset: usize,
}

fn attributes(nodes: &[Chunk<'_>], strings: &Strings) -> Result<Vec<Attribute>> {
    let mut attrs = Vec::new();
    for node in nodes.iter().filter(|n| n.kind == START) {
        let b = node.bytes;
        let ext = node.header;
        let element = strings.at(dword(b, ext + 4)?)?;
        let first = ext + word(b, ext + 8)? as usize;
        let size = word(b, ext + 10)? as usize;
        let count = word(b, ext + 12)? as usize;
        ensure!(
            size >= 20 && first + size * count <= b.len(),
            "Android 属性列表长度无效"
        );
        for i in 0..count {
            let p = first + size * i;
            let raw = dword(b, p + 8)?;
            let value_type = b[p + 15];
            let data = dword(b, p + 16)?;
            let value = if raw != NO_INDEX {
                Some(strings.at(raw)?.to_owned())
            } else if value_type == 3 {
                Some(strings.at(data)?.to_owned())
            } else {
                None
            };
            attrs.push(Attribute {
                element: element.into(),
                name: strings.at(dword(b, p + 4)?)?.into(),
                value,
                data,
                value_type,
                offset: node.offset + p,
            });
        }
    }
    Ok(attrs)
}

fn pool<'a, 'b>(nodes: &'a [Chunk<'b>]) -> Result<&'a Chunk<'b>> {
    nodes
        .iter()
        .find(|n| n.kind == POOL)
        .context("缺少 Android 字符串池")
}
fn id_from(attrs: &[Attribute]) -> Result<&str> {
    attrs
        .iter()
        .find(|a| a.element == "manifest" && a.name == "package")
        .and_then(|a| a.value.as_deref())
        .context("AndroidManifest.xml 缺少包名")
}

pub struct Identity<'a> {
    pub application_id: &'a str,
    pub title: &'a str,
    pub version: &'a str,
    pub code: u32,
    pub min_sdk: u32,
    pub target_sdk: u32,
    pub orientation: Option<&'a str>,
}

impl<'a> Identity<'a> {
    pub fn read(m: &'a Value, wine: bool) -> Result<Self> {
        let string = |key: &str| {
            m[key]
                .as_str()
                .with_context(|| format!("缺少打包参数 {key}"))
        };
        let number = |key: &str| {
            m[key]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .with_context(|| format!("无效的打包参数 {key}"))
        };
        let landscape = &m["runtimeSettingsSnapshot"]["runtimeAutoLandscapeEnabled"];
        let auto =
            !matches!(landscape.as_str(), Some("0" | "false" | "off" | "no")) && landscape != false;
        Ok(Self {
            application_id: string("packageApplicationId")?,
            title: string("packageGameTitle")?,
            version: string("packageVersionName")?,
            code: number("packageVersionCode")?,
            min_sdk: number("packageMinSdk")?,
            target_sdk: number("packageTargetSdk")?,
            orientation: wine.then_some(if auto {
                "sensorLandscape"
            } else {
                "unspecified"
            }),
        })
    }
}

pub struct ManifestEdit {
    pub bytes: Vec<u8>,
    pub icons: HashSet<u32>,
}

pub fn rewrite_manifest(
    bytes: &[u8],
    expected: &str,
    id: &Identity<'_>,
    launcher: &str,
) -> Result<ManifestEdit> {
    let nodes = chunks(bytes, XML)?;
    let old_pool = pool(&nodes)?;
    let mut strings = Strings::parse(old_pool)?;
    let attrs = attributes(&nodes, &strings)?;
    let original = id_from(&attrs)?;
    ensure!(
        original == expected,
        "打包壳包名不匹配，期望 {expected}，实际 {original}"
    );
    ensure!(
        original != id.application_id,
        "打包应用不能使用打包壳的包名"
    );
    ensure!(
        attrs.iter().any(
            |a| matches!(a.element.as_str(), "activity" | "activity-alias")
                && a.name == "name"
                && a.value.as_deref() == Some(launcher)
        ),
        "模板缺少启动组件 {launcher}"
    );
    let mut out = bytes.to_vec();
    let mut written = HashSet::new();
    let mut icons = HashSet::new();
    let old_prefix = format!("{original}.");
    for a in &attrs {
        let mut integer = None;
        let text = match (a.element.as_str(), a.name.as_str()) {
            ("manifest", "package") => Some(id.application_id.to_owned()),
            ("manifest", "versionName") => Some(id.version.to_owned()),
            ("manifest", "versionCode") => {
                integer = Some(id.code);
                None
            }
            ("application" | "activity-alias", "label") => Some(id.title.to_owned()),
            ("application" | "activity-alias", "icon" | "roundIcon") if a.value_type == 1 => {
                icons.insert(a.data);
                continue;
            }
            ("uses-sdk", "minSdkVersion") => {
                integer = Some(id.min_sdk);
                None
            }
            ("uses-sdk", "targetSdkVersion") => {
                integer = Some(id.target_sdk);
                None
            }
            ("activity", "screenOrientation") if id.orientation.is_some() => {
                integer = Some(if id.orientation == Some("sensorLandscape") {
                    6
                } else {
                    NO_INDEX
                });
                None
            }
            ("provider", "authorities") | ("permission" | "uses-permission", "name") => {
                let Some(suffix) = a.value.as_deref().and_then(|v| v.strip_prefix(&old_prefix))
                else {
                    continue;
                };
                Some(format!("{}.{suffix}", id.application_id))
            }
            _ => continue,
        };
        written.insert((a.element.as_str(), a.name.as_str()));
        let offset = a.offset;
        out[offset + 12..offset + 15].copy_from_slice(&[8, 0, 0]);
        if let Some(value) = text {
            let index = strings.intern(value);
            put(&mut out, offset + 8, index);
            out[offset + 15] = 3;
            put(&mut out, offset + 16, index);
        } else if let Some(num) = integer {
            put(&mut out, offset + 8, NO_INDEX);
            out[offset + 15] = 0x10;
            put(&mut out, offset + 16, num);
        }
    }
    for field in [
        ("manifest", "package"),
        ("manifest", "versionCode"),
        ("manifest", "versionName"),
        ("uses-sdk", "minSdkVersion"),
        ("uses-sdk", "targetSdkVersion"),
        ("application", "label"),
    ] {
        ensure!(
            written.contains(&field),
            "模板缺少可编辑字段 {}.{}",
            field.0,
            field.1
        );
    }
    ensure!(
        id.orientation.is_none() || written.contains(&("activity", "screenOrientation")),
        "模板未声明游戏方向"
    );
    let pool_bytes = strings.encode(old_pool)?;
    out.splice(
        old_pool.offset..old_pool.offset + old_pool.bytes.len(),
        pool_bytes,
    );
    let len = out.len();
    put(&mut out, 4, len as u32);
    let readback = chunks(&out, XML)?;
    let values = attributes(&readback, &Strings::parse(pool(&readback)?)?)?;
    for a in &values {
        let ok = match (a.element.as_str(), a.name.as_str()) {
            ("manifest", "package") => a.value.as_deref() == Some(id.application_id),
            ("manifest", "versionName") => a.value.as_deref() == Some(id.version),
            ("manifest", "versionCode") => a.data == id.code,
            ("application" | "activity-alias", "label") => a.value.as_deref() == Some(id.title),
            ("uses-sdk", "minSdkVersion") => a.data == id.min_sdk,
            ("uses-sdk", "targetSdkVersion") => a.data == id.target_sdk,
            ("activity", "screenOrientation") if id.orientation.is_some() => {
                a.data
                    == if id.orientation == Some("sensorLandscape") {
                        6
                    } else {
                        NO_INDEX
                    }
            }
            ("provider", "authorities") => {
                !a.value
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&old_prefix))
                    || id.application_id.starts_with(&old_prefix)
            }
            _ => true,
        };
        ensure!(ok, "Android 清单回读不符，字段 {}.{}", a.element, a.name);
    }
    Ok(ManifestEdit { bytes: out, icons })
}

pub fn rewrite_resources(
    bytes: &mut [u8],
    expected: &str,
    application: &str,
    icons: &HashSet<u32>,
) -> Result<HashSet<String>> {
    let table = chunks(bytes, TABLE)?;
    let strings = Strings::parse(pool(&table)?)?;
    let mut package_fields = Vec::new();
    let mut paths = HashSet::new();
    for package in table.iter().filter(|c| c.kind == PACKAGE) {
        ensure!(package.header >= 268, "Android 资源包头不完整");
        let name = decode_u16(&package.bytes[12..268])?;
        if name.trim_end_matches('\0') != expected {
            continue;
        }
        package_fields.push(package.offset + 12);
        let pkg_id = dword(package.bytes, 8)?;
        for chunk in chunks(package.bytes, PACKAGE)?
            .into_iter()
            .filter(|c| c.kind == TYPE)
        {
            let b = chunk.bytes;
            ensure!(chunk.header >= 20, "Android 资源类型头不完整");
            let entry_count = dword(b, 12)? as usize;
            let data_start = dword(b, 16)? as usize;
            let upper = pkg_id << 24 | u32::from(b[8]) << 16;
            for &icon in icons.iter().filter(|&&i| i & 0xffff_0000 == upper) {
                let index = (icon & 0xffff) as usize;
                let offset = if b[9] & 1 != 0 {
                    let mut found = None;
                    for j in 0..entry_count {
                        let p = chunk.header + j * 4;
                        if word(b, p)? as usize == index {
                            found = Some(4 * word(b, p + 2)? as usize);
                            break;
                        }
                    }
                    let Some(offset) = found else { continue };
                    offset
                } else if index >= entry_count {
                    continue;
                } else if b[9] & 2 != 0 {
                    let offset = word(b, chunk.header + index * 2)?;
                    if offset == u16::MAX {
                        continue;
                    }
                    4 * offset as usize
                } else {
                    let offset = dword(b, chunk.header + index * 4)?;
                    if offset == NO_INDEX {
                        continue;
                    }
                    offset as usize
                };
                let pos = data_start + offset;
                let flags = word(b, pos + 2)?;
                if flags & 1 != 0 {
                    continue;
                }
                let (kind, data) = if flags & 8 != 0 {
                    ((flags >> 8) as u8, dword(b, pos + 4)?)
                } else {
                    let v = pos + word(b, pos)? as usize;
                    (*b.get(v + 3).context("图标资源条目越界")?, dword(b, v + 4)?)
                };
                if kind == 3 {
                    let path = strings.at(data)?;
                    if path.starts_with("res/") && path.ends_with(".png") {
                        paths.insert(path.to_owned());
                    }
                }
            }
        }
    }
    ensure!(
        package_fields.len() == 1,
        "资源表未找到唯一的模板包名 {expected}"
    );
    let start = package_fields[0];
    let field = &mut bytes[start..start + 256];
    let new: Vec<_> = application
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    if new.len() > 254 {
        bail!("资源表包名超过 127 个 UTF-16 字符");
    }
    field.fill(0);
    field[..new.len()].copy_from_slice(&new);
    ensure!(
        decode_u16(field)?.trim_end_matches('\0') == application,
        "资源表包名回读不符"
    );
    Ok(paths)
}
