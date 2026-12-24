// Super Files by Don PELY
// Copyright (C) 2026 Don PELY
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version, WITH the additional term in GPLv3 section
// 7(b) requiring preservation of the author attribution
// "Super Files by Don PELY — Copyright (C) 2026 Don PELY" in this material
// and in Appropriate Legal Notices. See NOTICE.md.
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details.

//! Minimal Apple binary-plist reader for Procreate `Document.archive` files.
//!
//! A `.procreate` document description is a `bplist00` file holding an
//! NSKeyedArchiver graph: `$top.root` leads to a `SilicaDocument` dict with a
//! `size` string (`"{2048, 2048}"`) and an `unwrappedLayers` array of
//! `SilicaLayer`/`SilicaGroup` dicts (`name`, nested `children`). This module
//! reads exactly that shape — ints, reals, dates, data, strings, UIDs, arrays,
//! sets and dicts — with hard caps (depth, node budget, object count) so a
//! damaged file can only yield `None`, never hang or blow memory. Anything it
//! cannot understand degrades to empty metadata; callers still show artwork.

const MAX_OBJECTS: usize = 200_000;
const MAX_NODES: usize = 50_000;
const MAX_DEPTH: usize = 32;
pub const MAX_DOC_LAYERS: usize = 200;

/// Decoder is complete; the walker only reads Str/Uid/Array/Dict.
#[derive(Debug, Clone)]
#[allow(dead_code)]
enum Obj {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Data(Vec<u8>),
    Str(String),
    Uid(usize),
    Array(Vec<usize>),
    Dict(Vec<(usize, usize)>),
}

struct Table<'a> {
    bytes: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
}

fn read_usize(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    if len == 0 || len > 8 || at.saturating_add(len) > bytes.len() {
        return None;
    }
    let mut v: usize = 0;
    for &b in &bytes[at..at + len] {
        v = (v << 8) | b as usize;
    }
    Some(v)
}

impl<'a> Table<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 8 + 32 || &bytes[..8] != b"bplist00" {
            return None;
        }
        let trailer = &bytes[bytes.len() - 32..];
        let offset_size = trailer[6] as usize;
        let ref_size = trailer[7] as usize;
        if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
            return None;
        }
        let mut num = [0u8; 8];
        num.copy_from_slice(&trailer[8..16]);
        let num_objects = u64::from_be_bytes(num) as usize;
        if num_objects == 0 || num_objects > MAX_OBJECTS {
            return None;
        }
        let mut tab = [0u8; 8];
        tab.copy_from_slice(&trailer[24..32]);
        let table_off = u64::from_be_bytes(tab) as usize;
        let mut offsets = Vec::with_capacity(num_objects);
        for i in 0..num_objects {
            let at = table_off.checked_add(i.checked_mul(offset_size)?)?;
            let off = read_usize(bytes, at, offset_size)?;
            if off >= bytes.len() {
                return None;
            }
            offsets.push(off);
        }
        Some(Table { bytes, offsets, ref_size })
    }

    fn top(&self) -> Option<usize> {
        let trailer = &self.bytes[self.bytes.len() - 32..];
        let mut top = [0u8; 8];
        top.copy_from_slice(&trailer[16..24]);
        let idx = u64::from_be_bytes(top) as usize;
        if idx < self.offsets.len() {
            Some(idx)
        } else {
            None
        }
    }

    /// Decode one object. Returns the value plus bytes consumed.
    fn decode(&self, at: usize) -> Option<(Obj, usize)> {
        let marker = *self.bytes.get(at)?;
        let (kind, mut len) = (marker >> 4, (marker & 0x0f) as usize);
        let mut pos = at + 1;
        if kind != 0x0 && kind != 0x1 && kind != 0x2 && kind != 0x3 && kind != 0x8 && len == 0x0f {
            let (n, used) = self.decode_int_at(pos)?;
            pos += used;
            len = n;
        }
        match kind {
            0x0 => match marker {
                0x00 => Some((Obj::Null, 1)),
                0x08 => Some((Obj::Bool(false), 1)),
                0x09 => Some((Obj::Bool(true), 1)),
                _ => Some((Obj::Null, 1)),
            },
            0x1 => {
                let bytes = 1usize << len;
                if len > 3 || pos + bytes > self.bytes.len() {
                    return None;
                }
                let mut raw = [0u8; 8];
                raw[8 - bytes..].copy_from_slice(&self.bytes[pos..pos + bytes]);
                let unsigned = u64::from_be_bytes(raw);
                let val = (unsigned as i64) >> ((8 - bytes) * 8);
                Some((Obj::Int(val), 1 + bytes))
            }
            0x2 => {
                let bytes = 1usize << len;
                if (bytes != 4 && bytes != 8) || pos + bytes > self.bytes.len() {
                    return None;
                }
                let val = if bytes == 4 {
                    f32::from_be_bytes(self.bytes[pos..pos + 4].try_into().ok()?) as f64
                } else {
                    f64::from_be_bytes(self.bytes[pos..pos + 8].try_into().ok()?)
                };
                Some((Obj::Float(val), 1 + bytes))
            }
            0x3 if len == 3 => {
                if pos + 8 > self.bytes.len() {
                    return None;
                }
                let val = f64::from_be_bytes(self.bytes[pos..pos + 8].try_into().ok()?);
                Some((Obj::Float(val), 9))
            }
            0x4 => {
                if pos + len > self.bytes.len() {
                    return None;
                }
                Some((Obj::Data(self.bytes[pos..pos + len].to_vec()), pos + len - at))
            }
            0x5 => {
                if pos + len > self.bytes.len() {
                    return None;
                }
                let s = std::str::from_utf8(&self.bytes[pos..pos + len]).unwrap_or("").to_string();
                Some((Obj::Str(s), pos + len - at))
            }
            0x6 => {
                let end = pos.checked_add(len.checked_mul(2)?)?;
                if end > self.bytes.len() {
                    return None;
                }
                let units: Vec<u16> = self.bytes[pos..end]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                Some((Obj::Str(String::from_utf16_lossy(&units)), end - at))
            }
            0x8 => {
                let bytes = len + 1;
                if bytes > 8 || pos + bytes > self.bytes.len() {
                    return None;
                }
                let mut v: u64 = 0;
                for &b in &self.bytes[pos..pos + bytes] {
                    v = (v << 8) | b as u64;
                }
                Some((Obj::Uid(v as usize), 1 + bytes))
            }
            0xa | 0xc => {
                if len > 1_000_000 {
                    return None;
                }
                let mut refs = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    refs.push(read_usize(self.bytes, pos, self.ref_size)?);
                    pos += self.ref_size;
                }
                if refs.iter().any(|&r| r >= self.offsets.len()) {
                    return None;
                }
                Some((Obj::Array(refs), pos - at))
            }
            0xd => {
                if len > 1_000_000 {
                    return None;
                }
                let mut keys = Vec::with_capacity(len.min(1024));
                let mut vals = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    keys.push(read_usize(self.bytes, pos, self.ref_size)?);
                    pos += self.ref_size;
                }
                for _ in 0..len {
                    vals.push(read_usize(self.bytes, pos, self.ref_size)?);
                    pos += self.ref_size;
                }
                if keys.iter().chain(vals.iter()).any(|&r| r >= self.offsets.len()) {
                    return None;
                }
                Some((Obj::Dict(keys.into_iter().zip(vals).collect()), pos - at))
            }
            _ => None,
        }
    }

    fn decode_int_at(&self, at: usize) -> Option<(usize, usize)> {
        let marker = *self.bytes.get(at)?;
        if marker >> 4 != 0x1 {
            return None;
        }
        let bytes = 1usize << (marker & 0x0f);
        if bytes > 8 || at + 1 + bytes > self.bytes.len() {
            return None;
        }
        let mut v: usize = 0;
        for &b in &self.bytes[at + 1..at + 1 + bytes] {
            v = (v << 8) | b as usize;
        }
        Some((v, 1 + bytes))
    }

    fn object(&self, idx: usize) -> Option<Obj> {
        let at = *self.offsets.get(idx)?;
        self.decode(at).map(|(o, _)| o)
    }
}

/// What we keep from a Procreate document description.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcreateDoc {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<String>,
}

fn parse_size_string(s: &str) -> Option<(u32, u32)> {
    let inner = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut parts = inner.split(',');
    let w: u32 = parts.next()?.trim().parse().ok()?;
    let h: u32 = parts.next()?.trim().parse().ok()?;
    Some((w, h))
}

struct Walker<'a> {
    table: &'a Table<'a>,
    budget: usize,
}

impl Walker<'_> {
    /// Follow UID hops (NSKeyedArchive values are UID references).
    fn deref(&self, idx: usize) -> Option<usize> {
        let mut cur = idx;
        for _ in 0..8 {
            match self.table.object(cur)? {
                Obj::Uid(u) if u < self.table.offsets.len() => cur = u,
                _ => return Some(cur),
            }
        }
        None
    }

    fn dict_get(&mut self, dict_idx: usize, key: &str) -> Option<usize> {
        let dict_idx = self.deref(dict_idx)?;
        let Obj::Dict(pairs) = self.table.object(dict_idx)? else {
            return None;
        };
        for (k, v) in pairs {
            if self.budget == 0 {
                return None;
            }
            self.budget -= 1;
            let k = self.deref(k)?;
            if let Obj::Str(name) = self.table.object(k)? {
                if name == key {
                    return self.deref(v);
                }
            }
        }
        None
    }

    fn as_str(&self, idx: usize) -> Option<String> {
        match self.table.object(self.deref(idx)?)? {
            Obj::Str(s) => Some(s),
            _ => None,
        }
    }

    fn array_items(&mut self, idx: usize) -> Option<Vec<usize>> {
        let idx = self.deref(idx)?;
        match self.table.object(idx)? {
            Obj::Array(items) => Some(items),
            Obj::Dict(pairs) => {
                // NSKeyedArchive arrays are dicts with an NS.objects list.
                for (k, v) in pairs {
                    if self.budget == 0 {
                        return None;
                    }
                    self.budget -= 1;
                    let k = self.deref(k)?;
                    if let Obj::Str(name) = self.table.object(k)? {
                        if name == "NS.objects" {
                            let v = self.deref(v)?;
                            if let Obj::Array(items) = self.table.object(v)? {
                                return Some(items);
                            }
                            return None;
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn collect_layers(&mut self, idx: usize, depth: usize, out: &mut Vec<String>) {
        if depth > MAX_DEPTH || out.len() >= MAX_DOC_LAYERS {
            return;
        }
        let Some(items) = self.array_items(idx) else { return };
        for item in items {
            if out.len() >= MAX_DOC_LAYERS {
                return;
            }
            let Some(target) = self.deref(item) else { continue };
            let name = self.dict_get(target, "name").and_then(|n| self.as_str(n));
            if let Some(name) = name {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    out.push(name);
                }
            }
            if let Some(children) = self.dict_get(target, "children") {
                self.collect_layers(children, depth + 1, out);
            }
        }
    }
}

/// Read canvas size + layer names from a Procreate `Document.archive`.
/// Returns `None` when the archive is missing structure; callers degrade to
/// artwork-only rather than failing the preview.
pub fn parse_procreate_doc(bytes: &[u8]) -> Option<ProcreateDoc> {
    let table = Table::parse(bytes)?;
    let mut w = Walker { table: &table, budget: MAX_NODES };
    let top = table.top()?;
    let inner = w.dict_get(top, "$top")?;
    let doc = w.dict_get(inner, "root")?;
    let (mut width, mut height) = (0u32, 0u32);
    if let Some(size_idx) = w.dict_get(doc, "size") {
        if let Some(size) = w.as_str(size_idx) {
            if let Some((sw, sh)) = parse_size_string(&size) {
                width = sw;
                height = sh;
            }
        }
    }
    let mut layers = Vec::new();
    if let Some(list) = w.dict_get(doc, "unwrappedLayers") {
        w.collect_layers(list, 0, &mut layers);
    }
    Some(ProcreateDoc { width, height, layers })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimal bplist writer (tests only): objects appended in order, 1-byte
    /// refs, minimal offset width. Mirrors real NSKeyedArchive shape: strings
    /// inline, object references via UID objects.
    struct BD {
        objs: Vec<Vec<u8>>,
    }

    impl BD {
        fn new() -> Self {
            BD { objs: Vec::new() }
        }

        fn push(&mut self, bytes: Vec<u8>) -> usize {
            self.objs.push(bytes);
            self.objs.len() - 1
        }

        fn header(out: &mut Vec<u8>, kind: u8, len: usize) {
            if len < 15 {
                out.push(kind << 4 | len as u8);
            } else {
                out.push(kind << 4 | 0x0f);
                let bytes: u32 = if len < 256 { 1 } else if len < 65536 { 2 } else { 4 };
                out.push(0x10 | bytes.trailing_zeros() as u8);
                for i in (0..bytes).rev() {
                    out.push((len >> (i * 8)) as u8);
                }
            }
        }

        fn str(&mut self, s: &str) -> usize {
            let mut o = Vec::new();
            Self::header(&mut o, 0x5, s.len());
            o.extend_from_slice(s.as_bytes());
            self.push(o)
        }

        fn uid(&mut self, id: usize) -> usize {
            assert!(id < 256, "fixture too large for 1-byte refs");
            self.push(vec![0x80, id as u8])
        }

        fn array(&mut self, items: &[usize]) -> usize {
            let mut o = Vec::new();
            Self::header(&mut o, 0xa, items.len());
            for i in items {
                o.push(*i as u8);
            }
            self.push(o)
        }

        fn dict(&mut self, pairs: &[(usize, usize)]) -> usize {
            let mut o = Vec::new();
            Self::header(&mut o, 0xd, pairs.len());
            for (k, _) in pairs {
                o.push(*k as u8);
            }
            for (_, v) in pairs {
                o.push(*v as u8);
            }
            self.push(o)
        }

        /// NSKeyedArchive-style array: dict {"NS.objects": [...]}.
        fn ns_array(&mut self, items: &[usize]) -> usize {
            let arr = self.array(items);
            let key = self.str("NS.objects");
            let r = self.uid(arr);
            self.dict(&[(key, r)])
        }

        fn finish(self, top: usize) -> Vec<u8> {
            let mut out = b"bplist00".to_vec();
            let mut offsets = Vec::new();
            for o in &self.objs {
                offsets.push(out.len());
                out.extend_from_slice(o);
            }
            let table_at = out.len();
            let max_off = offsets.iter().max().copied().unwrap_or(0);
            let off_size: usize = if max_off < 256 { 1 } else { 2 };
            for o in &offsets {
                for i in (0..off_size).rev() {
                    out.push((o >> (i * 8)) as u8);
                }
            }
            out.extend_from_slice(&[0u8; 6]);
            out.push(off_size as u8);
            out.push(1u8);
            out.extend_from_slice(&(self.objs.len() as u64).to_be_bytes());
            out.extend_from_slice(&(top as u64).to_be_bytes());
            out.extend_from_slice(&(table_at as u64).to_be_bytes());
            out
        }
    }

    pub(crate) fn procreate_fixture() -> Vec<u8> {
        let mut b = BD::new();
        let k_top = b.str("$top");
        let k_root = b.str("root");
        let k_size = b.str("size");
        let k_layers = b.str("unwrappedLayers");
        let k_name = b.str("name");
        let k_children = b.str("children");
        let v_size = b.str("{1024, 768}");
        let v_sketch = b.str("Sketch");
        let v_ink = b.str("Ink");
        let v_group = b.str("Group");
        let v_shade = b.str("Shade");
        // Layer dicts reference names directly; containers via UID (real shape).
        let d_sketch = b.dict(&[(k_name, v_sketch)]);
        let r_sketch = b.uid(d_sketch);
        let d_ink = b.dict(&[(k_name, v_ink)]);
        let r_ink = b.uid(d_ink);
        let nested = b.dict(&[(k_name, v_shade)]);
        let r_nested = b.uid(nested);
        let kids = b.ns_array(&[r_nested]);
        let r_kids = b.uid(kids);
        let group = b.dict(&[(k_name, v_group), (k_children, r_kids)]);
        let r_group = b.uid(group);
        let layers = b.ns_array(&[r_sketch, r_group, r_ink]);
        let r_layers = b.uid(layers);
        let doc = b.dict(&[(k_size, v_size), (k_layers, r_layers)]);
        let r_doc = b.uid(doc);
        let inner = b.dict(&[(k_root, r_doc)]);
        let r_inner = b.uid(inner);
        let root = b.dict(&[(k_top, r_inner)]);
        b.finish(root)
    }

    #[test]
    fn procreate_roundtrip_layers_and_size() {
        let doc = parse_procreate_doc(&procreate_fixture()).unwrap();
        assert_eq!((doc.width, doc.height), (1024, 768));
        assert_eq!(doc.layers, vec!["Sketch".to_string(), "Group".to_string(), "Shade".to_string(), "Ink".to_string()]);
    }

    #[test]
    fn damaged_archives_fail_or_degrade() {
        assert!(parse_procreate_doc(b"not a plist at all").is_none());
        assert!(parse_procreate_doc(b"bplist00short").is_none());
        assert!(parse_procreate_doc(&[]).is_none());
        // Valid bplist, wrong shape (top-level int): no document.
        let mut b = BD::new();
        let mut o = vec![0x13];
        o.extend_from_slice(&42i64.to_be_bytes());
        let top = b.push(o);
        assert!(parse_procreate_doc(&b.finish(top)).is_none());
        // Right shape, missing keys: degrades to empty metadata, not None.
        let mut b = BD::new();
        let k_top = b.str("$top");
        let k_root = b.str("root");
        let doc = b.dict(&[]);
        let r_doc = b.uid(doc);
        let inner = b.dict(&[(k_root, r_doc)]);
        let r_inner = b.uid(inner);
        let root = b.dict(&[(k_top, r_inner)]);
        let degraded = parse_procreate_doc(&b.finish(root)).unwrap();
        assert_eq!((degraded.width, degraded.height), (0, 0));
        assert!(degraded.layers.is_empty());
        // Bad size strings never panic, just yield 0x0.
        assert_eq!(parse_size_string("nope"), None);
        assert_eq!(parse_size_string("{1,}"), None);
        assert_eq!(parse_size_string("{a, b}"), None);
    }
}
