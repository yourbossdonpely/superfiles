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

//! Parquet metadata preview (.parquet): schema, column types, row count.
//!
//! Reads ONLY the footer (last 8 bytes: metadata_len + "PAR1"), then walks
//! the Thrift Compact Protocol FileMetaData with a purpose-built reader
//! (no parquet crate dependency). Reports columns (name, physical type,
//! logical/converted annotation, repetition, path), num_rows, num_row_groups,
//! row-group byte sizes, created_by and key-value metadata. Display only.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const PARQUET_FOOTER_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParquetColumn {
    pub path: String,
    pub physical_type: String,
    pub logical_type: String,
    pub repetition: String,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParquetPreview {
    pub num_rows: i64,
    pub num_row_groups: usize,
    pub created_by: String,
    pub columns: Vec<ParquetColumn>,
    pub row_group_rows: Vec<i64>,
    pub key_value: HashMap<String, String>,
    pub total_byte_size: i64,
    pub file_size: u64,
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Result<u64, String> {
        let mut result: u64 = 0;
        let mut shift = 0u32;
        loop {
            let b = *self.buf.get(self.pos).ok_or("unexpected end of parquet footer")?;
            self.pos += 1;
            result |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 63 {
                return Err("varint overflow in parquet footer".into());
            }
        }
        Ok(result)
    }
    fn zigzag(&mut self) -> Result<i64, String> {
        let n = self.varint()?;
        Ok(((n >> 1) as i64) ^ -((n & 1) as i64))
    }
    fn bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(len).ok_or("length overflow")?;
        let s = self.buf.get(self.pos..end).ok_or("unexpected end of parquet footer")?;
        self.pos = end;
        Ok(s)
    }
    fn string(&mut self) -> Result<String, String> {
        let len = self.varint()? as usize;
        Ok(String::from_utf8_lossy(self.bytes(len)?).into_owned())
    }
    fn skip(&mut self, ty: u8) -> Result<(), String> {
        match ty {
            1 | 2 => {
                self.bytes(1)?;
            }
            3 => {
                self.bytes(2)?;
            }
            4 => {
                self.bytes(4)?;
            }
            5 => {
                self.bytes(8)?;
            }
            6 => {
                self.varint()?;
            }
            7 => {
                self.zigzag()?;
            }
            8 => {
                let len = self.varint()? as usize;
                self.bytes(len)?;
            }
            9 | 10 => {
            }
            11 => {
                let kt = self.varint()? as u8;
                let vt = self.varint()? as u8;
                let n = self.varint()?;
                for _ in 0..n {
                    self.skip(kt)?;
                    self.skip(vt)?;
                }
            }
            12 => {
                self.skip_struct()?;
            }
            _ => return Err(format!("unknown thrift compact type {}", ty)),
        }
        Ok(())
    }
    fn skip_struct(&mut self) -> Result<(), String> {
        let mut last_id: i16 = 0;
        loop {
            let b = self.next_byte()?;
            if b == 0 {
                break;
            }
            let delta = (b >> 4) & 0x0f;
            let ty = b & 0x0f;
            if delta == 0 {
                last_id = self.zigzag()? as i16;
            } else {
                last_id += delta as i16;
            }
            let _ = last_id;
            self.skip(ty)?;
        }
        Ok(())
    }
    fn next_byte(&mut self) -> Result<u8, String> {
        let b = *self.buf.get(self.pos).ok_or("unexpected end of parquet footer")?;
        self.pos += 1;
        Ok(b)
    }
}

/// One parsed struct field: (field_id, compact_type, value payloads collected by caller via closures is complex;
/// instead callers drive the loop themselves.)
fn physical_name(t: i64) -> &'static str {
    match t {
        0 => "BOOLEAN",
        1 => "INT32",
        2 => "INT64",
        3 => "INT96",
        4 => "FLOAT",
        5 => "DOUBLE",
        6 => "BYTE_ARRAY",
        7 => "FIXED_LEN_BYTE_ARRAY",
        _ => "UNKNOWN",
    }
}

fn logical_name(id: i16, inner: &str) -> String {
    match id {
        1 => "STRING".into(),
        2 => "MAP".into(),
        3 => "LIST".into(),
        4 => "ENUM".into(),
        5 => "DECIMAL".into(),
        6 => "DATE".into(),
        7 => "TIME".into(),
        8 => "TIMESTAMP".into(),
        9 => "INTEGER".into(),
        10 => "UNKNOWN".into(),
        11 => "JSON".into(),
        12 => "BSON".into(),
        13 => "UUID".into(),
        14 => "FLOAT16".into(),
        15 => "VARIANT".into(),
        16 => "GEOMETRY".into(),
        17 => "GEOGRAPHY".into(),
        _ => inner.to_string(),
    }
}

fn converted_name(id: i64) -> &'static str {
    match id {
        0 => "UTF8",
        1 => "MAP",
        2 => "MAP_KEY_VALUE",
        3 => "LIST",
        4 => "ENUM",
        5 => "DECIMAL",
        6 => "DATE",
        7 => "TIME_MICROS",
        8 => "TIMESTAMP_MICROS",
        9 => "UINT_8",
        10 => "UINT_16",
        11 => "UINT_32",
        12 => "UINT_64",
        13 => "INT_8",
        14 => "INT_16",
        15 => "INT_32",
        16 => "INT_64",
        17 => "JSON",
        18 => "BSON",
        19 => "INTERVAL",
        _ => "",
    }
}

/// Parse one SchemaElement struct. Returns (name, type_id_opt, repetition_opt, converted_opt, logical_id_opt, field_id_opt).
fn parse_schema_element(r: &mut Reader) -> Result<(String, Option<i64>, Option<i64>, Option<i64>, Option<i16>, Option<i32>), String> {
    let mut name = String::new();
    let mut ty: Option<i64> = None;
    let mut repetition: Option<i64> = None;
    let mut converted: Option<i64> = None;
    let mut logical_id: Option<i16> = None;
    let mut field_id: Option<i32> = None;
    let mut last_id: i16 = 0;
    loop {
        let b = r.next_byte()?;
        if b == 0 {
            break;
        }
        let delta = ((b >> 4) & 0x0f) as i16;
        let cty = b & 0x0f;
        let fid = if delta == 0 { r.zigzag()? as i16 } else { last_id + delta };
        last_id = fid;
        match fid {
            1 => {
                // type (i32 enum) zigzag varint
                ty = Some(r.zigzag()?);
            }
            2 => {
                // type_length i32 (skip value)
                let _ = r.zigzag()?;
            }
            3 => {
                repetition = Some(r.zigzag()?);
            }
            4 => {
                name = r.string()?;
            }
            5 => {
                let _ = r.zigzag()?; // num_children
            }
            6 => {
                converted = Some(r.zigzag()?);
            }
            7 => {
                // scale i32 skip
                let _ = r.zigzag()?;
            }
            8 => {
                // precision skip
                let _ = r.zigzag()?;
            }
            9 => {
                // field_id
                field_id = Some(r.zigzag()? as i32);
            }
            10 => {
                // logicalType union: single-field struct; read its field id as logical kind
                let inner = r.next_byte()?;
                if inner != 0 {
                    let d = ((inner >> 4) & 0x0f) as i16;
                    logical_id = Some(if d == 0 { r.zigzag()? as i16 } else { d });
                    // skip the rest of the union payload generically
                    let mut sub_last: i16 = 0;
                    let mut payload_ty = inner & 0x0f;
                    loop {
                        if payload_ty == 12 {
                            r.skip_struct()?;
                        } else {
                            r.skip(payload_ty)?;
                        }
                        let nb = r.next_byte().unwrap_or(0);
                        if nb == 0 {
                            break;
                        }
                        sub_last += ((nb >> 4) & 0x0f) as i16;
                        let _ = sub_last;
                        payload_ty = nb & 0x0f;
                    }
                }
            }
            _ => {
                r.skip(cty)?;
            }
        }
    }
    Ok((name, ty, repetition, converted, logical_id, field_id))
}

pub fn preview_parquet(path: &Path) -> Result<ParquetPreview, String> {
    let mut f = File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let file_size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if file_size < 12 {
        return Err(format!("'{}' is too small to be a parquet file.", path.display()));
    }
    f.seek(SeekFrom::End(-8)).map_err(|e| e.to_string())?;
    let mut tail = [0u8; 8];
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;
    if &tail[4..8] != b"PAR1" {
        return Err(format!("'{}' does not look like a parquet file (bad footer magic).", path.display()));
    }
    let footer_len = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as u64;
    if footer_len == 0 || footer_len > PARQUET_FOOTER_LIMIT || footer_len + 8 > file_size {
        return Err("Parquet footer length is invalid.".into());
    }
    f.seek(SeekFrom::Current(-(footer_len as i64) - 8)).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; footer_len as usize];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;

    let mut r = Reader { buf: &buf, pos: 0 };
    let mut num_rows: i64 = 0;
    let mut created_by = String::new();
    let mut columns: Vec<ParquetColumn> = Vec::new();
    let mut schema_pending: Vec<(String, Option<i64>, Option<i64>, Option<i64>, Option<i16>)> = Vec::new();
    let mut row_group_rows: Vec<i64> = Vec::new();
    let mut kv: HashMap<String, String> = HashMap::new();
    let mut total_byte_size: i64 = 0;

    let mut last_id: i16 = 0;
    loop {
        let b = r.next_byte()?;
        if b == 0 {
            break;
        }
        let delta = ((b >> 4) & 0x0f) as i16;
        let cty = b & 0x0f;
        let fid = if delta == 0 { r.zigzag()? as i16 } else { last_id + delta };
        last_id = fid;
        match fid {
            1 => {
                // version i32
                let _ = r.zigzag()?;
            }
            2 => {
                // schema list<SchemaElement> (type 9 = list)
                let hdr = r.next_byte()?;
                let elem_ty = hdr & 0x0f;
                let size = if (hdr >> 4) == 0x0f { r.varint()? } else { (hdr >> 4) as u64 };
                let _ = elem_ty;
                for _ in 0..size {
                    let (name, ty, rep, conv, logical, _field) = parse_schema_element(&mut r)?;
                    schema_pending.push((name, ty, rep, conv, logical));
                }
            }
            3 => {
                num_rows = r.zigzag()?;
            }
            4 => {
                // row_groups list<RowGroup>: size, then structs we mostly skip except num_rows (field 3)
                let hdr = r.next_byte()?;
                let size = if (hdr >> 4) == 0x0f { r.varint()? } else { (hdr >> 4) as u64 };
                for _ in 0..size {
                    let mut rg_rows: i64 = 0;
                    let mut sub_last: i16 = 0;
                    loop {
                        let sb = r.next_byte().unwrap_or(0);
                        if sb == 0 {
                            break;
                        }
                        let d = ((sb >> 4) & 0x0f) as i16;
                        let sty = sb & 0x0f;
                        let sfid = if d == 0 { match r.zigzag() { Ok(v) => v as i16, Err(_) => break } } else { sub_last + d };
                        sub_last = sfid;
                        if sfid == 3 {
                            rg_rows = r.zigzag().unwrap_or(0);
                        } else {
                            if r.skip(sty).is_err() {
                                break;
                            }
                        }
                    }
                    row_group_rows.push(rg_rows);
                }
            }
            5 => {
                // key_value_metadata list<KeyValue>: key(1)=string, value(2)=string opt
                let hdr = r.next_byte()?;
                let size = if (hdr >> 4) == 0x0f { r.varint()? } else { (hdr >> 4) as u64 };
                for _ in 0..size {
                    let mut key = String::new();
                    let mut val = String::new();
                    let mut sub_last: i16 = 0;
                    loop {
                        let sb = r.next_byte().unwrap_or(0);
                        if sb == 0 {
                            break;
                        }
                        let d = ((sb >> 4) & 0x0f) as i16;
                        let sty = sb & 0x0f;
                        let sfid = if d == 0 { match r.zigzag() { Ok(v) => v as i16, Err(_) => break } } else { sub_last + d };
                        sub_last = sfid;
                        match sfid {
                            1 => key = r.string().unwrap_or_default(),
                            2 => val = r.string().unwrap_or_default(),
                            _ => {
                                let _ = r.skip(sty);
                            }
                        }
                    }
                    if !key.is_empty() {
                        kv.insert(key, val);
                    }
                }
            }
            6 => {
                created_by = r.string()?;
            }
            7 => {
                total_byte_size = r.zigzag()?;
            }
            _ => {
                r.skip(cty)?;
            }
        }
    }

    // Build columns from schema elements (skip root element with no type).
    for (name, ty, rep, conv, logical) in &schema_pending {
        let Some(t) = ty else { continue };
        let phys = physical_name(*t);
        let logical_s = match (logical, conv) {
            (Some(lid), _) => logical_name(*lid, phys),
            (None, Some(c)) => {
                let cn = converted_name(*c);
                if cn.is_empty() { phys.to_string() } else { cn.to_string() }
            }
            _ => phys.to_string(),
        };
        let repetition = match rep {
            Some(0) => "REQUIRED",
            Some(1) => "OPTIONAL",
            Some(2) => "REPEATED",
            _ => "OPTIONAL",
        };
        columns.push(ParquetColumn {
            path: name.clone(),
            physical_type: phys.to_string(),
            logical_type: logical_s,
            repetition: repetition.to_string(),
            required: *rep == Some(0),
        });
    }

    Ok(ParquetPreview {
        num_rows,
        num_row_groups: row_group_rows.len(),
        created_by,
        columns,
        row_group_rows,
        key_value: kv,
        total_byte_size,
        file_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn zz(mut out: Vec<u8>, mut v: i64) -> Vec<u8> {
        // zigzag varint encode
        let mut u = ((v << 1) ^ (v >> 63)) as u64;
        v = 0;
        let _ = v;
        loop {
            let mut b = (u & 0x7f) as u8;
            u >>= 7;
            if u != 0 {
                b |= 0x80;
            }
            out.push(b);
            if u == 0 {
                break;
            }
        }
        out
    }

    #[test]
    fn rejects_non_parquet() {
        let dir = std::env::temp_dir().join(format!("sf-parquet-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("nope.parquet");
        std::fs::write(&p, b"hello world not parquet").unwrap();
        assert!(preview_parquet(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_minimal_footer() {
        // Build a minimal FileMetaData: version=1, num_rows=3, created_by="test-writer"
        // Field headers (compact): field id delta in high nibble, type in low.
        // zigzag type=5 (i32), string type=8.
        let mut buf: Vec<u8> = Vec::new();
        // field 1 (version, delta=1, type=5): 0x15, zigzag(1)=2
        buf.push(0x15);
        buf = zz(buf, 1);
        // field 3 (num_rows, delta=2, type=5): 0x25, zigzag(3)=6
        buf.push(0x25);
        buf = zz(buf, 3);
        // field 6 (created_by delta=3, type=8): 0x38, len varint 11, bytes
        buf.push(0x38);
        let s = b"test-writer";
        buf.push(s.len() as u8);
        buf.extend_from_slice(s);
        buf.push(0x00);
        let dir = std::env::temp_dir().join(format!("sf-parquet-test-{}-{}", std::process::id(), 7));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("mini.parquet");
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(b"PAR1").unwrap();
        f.write_all(&buf).unwrap();
        f.write_all(&(buf.len() as u32).to_le_bytes()).unwrap();
        f.write_all(b"PAR1").unwrap();
        drop(f);
        let prev = preview_parquet(&p).unwrap();
        assert_eq!(prev.num_rows, 3);
        assert_eq!(prev.created_by, "test-writer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
