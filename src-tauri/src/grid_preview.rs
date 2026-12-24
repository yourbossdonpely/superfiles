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

//! Grid previews for Super Files by Don PELY (IMP-050).
//!
//! Delimited text (CSV/TSV/PSV), SQLite databases, and workbooks (XLSX/ODS)
//! rendered through one grid model, following upstream Strata Files rules:
//! first row = header, numeric-column detection, stable numeric-aware sort,
//! paging with byte caps, read-only database access, strict workbook limits.

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

pub const DELIM_ROW_LIMIT: usize = 2000;
pub const DELIM_COL_LIMIT: usize = 300;
pub const SHEET_COL_LIMIT: usize = 256;
pub const ROWS_PER_PAGE: usize = 200;
pub const PAGE_BYTE_LIMIT: usize = 8 * 1024 * 1024;
pub const TABLE_LIMIT: usize = 500;
pub const SHEET_LIMIT: usize = 500;
pub const NAME_BYTE_LIMIT: usize = 1200;
pub const SHEET_XML_LIMIT: u64 = 16 * 1024 * 1024;
pub const ZIP_ENTRY_LIMIT: usize = 50_000;
pub const MAX_SCAN_ROWS: usize = 200_000;

/// One grid cell. Serialized plainly for the UI (`{t:"text",v}` etc.).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GridValue {
    pub t: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
}

impl GridValue {
    pub fn text(s: String) -> Self {
        GridValue { t: "text".into(), v: Some(s), n: None }
    }
    pub fn null() -> Self {
        GridValue { t: "null".into(), v: None, n: None }
    }
    pub fn blob(n: u64) -> Self {
        GridValue { t: "blob".into(), v: None, n: Some(n) }
    }
    pub fn display_len(&self) -> usize {
        match self.t.as_str() {
            "text" => self.v.as_ref().map(|s| s.len()).unwrap_or(0),
            _ => 8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridColumn {
    pub title: String,
    pub is_numeric: bool,
}

/// Parse like upstream GridNumber (currency, percent, grouping, exponent,
/// comma/dot locale handling): Some when the text is a number.
pub fn is_grid_number(value: &str) -> bool {
    grid_number_parts(value).is_some()
}

fn grid_number_parts(value: &str) -> Option<(bool, Vec<u8>, i64)> {
    if value.len() > 128 {
        return None;
    }
    let mut text = value.trim().to_string();
    let negative = text.starts_with('-');
    if text.starts_with('-') || text.starts_with('+') {
        text.remove(0);
    }
    if let Some(first) = text.chars().next() {
        if "$€£¥".contains(first) {
            text.remove(0);
        }
    }
    let percent = text.ends_with('%');
    if percent {
        text.pop();
    }
    text = text.replace(' ', "").replace('\'', "").replace('_', "");
    let parts: Vec<&str> = text.split(|c| c == 'e' || c == 'E').collect();
    if parts.len() > 2 || parts.is_empty() {
        return None;
    }
    let mut exponent: i64 = 0;
    if parts.len() == 2 {
        let mut suffix = parts[1];
        if suffix.starts_with('+') || suffix.starts_with('-') {
            suffix = &suffix[1..];
        }
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        exponent = parts[1].parse::<i64>().ok()?;
    }
    let mantissa = normalize_mantissa(parts[0]);
    let mparts: Vec<&str> = mantissa.split('.').collect();
    if mparts.len() > 2
        || !mparts.iter().any(|p| !p.is_empty())
        || !mparts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let raw: Vec<u8> = mparts.concat().bytes().collect();
    let digits: Vec<u8> = raw.into_iter().skip_while(|&b| b == b'0').collect();
    if digits.is_empty() {
        return Some((false, vec![], 0));
    }
    let fraction = if mparts.len() == 2 { mparts[1].len() } else { 0 } as i64;
    let base = exponent.checked_sub(fraction + if percent { 2 } else { 0 })?;
    let magnitude = base.checked_add(digits.len() as i64)?;
    Some((negative, digits, magnitude))
}

fn normalize_mantissa(m: &str) -> String {
    if !m.contains(',') {
        return m.to_string();
    }
    if let (Some(dot), Some(comma)) = (m.rfind('.'), m.rfind(',')) {
        if dot > comma {
            return m.replace(',', "");
        }
        return m.replace('.', "").replace(',', ".");
    }
    let groups: Vec<&str> = m.split(',').collect();
    let grouped = groups.len() > 1
        && !groups.first().map(|s| s.is_empty()).unwrap_or(true)
        && groups.iter().skip(1).all(|g| g.len() == 3);
    m.replace(',', if grouped { "" } else { "." })
}

/// A column is numeric when ≥90% of its non-empty sample values parse.
pub fn detect_numeric(rows: &[Vec<GridValue>], col: usize) -> bool {
    let mut numbers = 0usize;
    let mut filled = 0usize;
    for row in rows.iter().take(200) {
        let Some(cell) = row.get(col) else { continue };
        if cell.t != "text" {
            continue;
        }
        let Some(v) = cell.v.as_deref() else { continue };
        if v.is_empty() {
            continue;
        }
        filled += 1;
        if is_grid_number(v) {
            numbers += 1;
        }
    }
    filled > 0 && numbers * 10 >= filled * 9
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelimPage {
    pub separator: String,
    pub columns: Vec<GridColumn>,
    pub rows: Vec<Vec<GridValue>>,
    pub total_rows: usize,
    pub has_more: bool,
}

/// Preview a delimited file: sniff the separator, parse RFC 4180 records
/// (quoted separators/newlines, doubled quotes), first row = header.
/// `offset` skips that many data rows; pages hold 2000 rows / 8MB.
pub fn preview_delimited(path: &Path, offset: usize) -> Result<DelimPage, String> {
    let bytes = read_capped(path, 128 * 1024 * 1024, "This file is too large to preview.")?;
    if bytes.is_empty() {
        return Err("This file is empty.".to_string());
    }
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return Err("This file is not text and can’t be previewed as a table.".to_string());
    }
    let mut start = 0usize;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        start = 3;
    }
    let text = String::from_utf8(bytes[start..].to_vec()).unwrap_or_else(|_| cp1252_decode(&bytes[start..]));
    let sep = sniff_separator(&text);
    let sep_name = match sep {
        b',' => ",",
        b';' => ";",
        b'\t' => "tab",
        b'|' => "|",
        _ => ",",
    }
    .to_string();
    let records = parse_records(&text, sep as char);
    let mut records = records.into_iter();
    let header_raw: Vec<String> = loop {
        match records.next() {
            None => return Err("This file has no rows to show.".to_string()),
            Some(r) if r.len() == 1 && r[0].is_empty() => continue,
            Some(r) => break r,
        }
    };
    let mut data_rows: Vec<Vec<String>> = Vec::new();
    let mut scanned: usize = 0;
    for r in records {
        if r.len() == 1 && r[0].is_empty() {
            continue;
        }
        if scanned >= offset && data_rows.len() < DELIM_ROW_LIMIT {
            data_rows.push(r);
        }
        scanned += 1;
        if scanned > MAX_SCAN_ROWS + offset {
            break;
        }
    }
    let total_rows = scanned;
    let width = DELIM_COL_LIMIT.min(header_raw.len().max(data_rows.iter().map(|r| r.len()).max().unwrap_or(0)).max(1));
    let columns: Vec<GridColumn> = (0..width)
        .map(|i| {
            let title = header_raw
                .get(i)
                .map(|h| h.chars().take(256).collect::<String>().trim().to_string())
                .unwrap_or_default();
            GridColumn {
                title: if title.is_empty() { format!("Column {}", i + 1) } else { title },
                is_numeric: false,
            }
        })
        .collect();
    let mut rows: Vec<Vec<GridValue>> = data_rows
        .into_iter()
        .map(|r| {
            (0..width)
                .map(|i| GridValue::text(r.get(i).cloned().unwrap_or_default()))
                .collect()
        })
        .collect();
    // Page byte cap: trim trailing rows past 8MB of cell text.
    let mut bytes_used = 0usize;
    let mut kept = rows.len();
    for (i, row) in rows.iter().enumerate() {
        bytes_used += row.iter().map(|c| c.display_len()).sum::<usize>();
        if bytes_used > PAGE_BYTE_LIMIT && i > 0 {
            kept = i;
            break;
        }
    }
    rows.truncate(kept);
    let has_more = total_rows > offset + rows.len();
    let mut columns = columns;
    for (i, col) in columns.iter_mut().enumerate() {
        col.is_numeric = detect_numeric(&rows, i);
    }
    Ok(DelimPage { separator: sep_name, columns, rows, total_rows, has_more })
}

fn read_capped(path: &Path, cap: u64, msg: &str) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut buf = Vec::new();
    let n = f
        .by_ref()
        .take(cap + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if n as u64 > cap {
        return Err(msg.to_string());
    }
    Ok(buf)
}

fn cp1252_decode(bytes: &[u8]) -> String {
    const TABLE: [char; 32] = [
        '€', '\u{FFFD}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{FFFD}', 'Ž', '\u{FFFD}',
        '\u{FFFD}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{FFFD}', 'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else if b < 0xA0 {
                TABLE[(b - 0x80) as usize]
            } else {
                char::from_u32(b as u32).unwrap_or('\u{FFFD}')
            }
        })
        .collect()
}

/// The candidate splitting the first lines into the most consistent field
/// count (upstream scoring: lines*1000 + fields).
fn sniff_separator(text: &str) -> u8 {
    let candidates: [u8; 4] = [b',', b';', b'\t', b'|'];
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(20).collect();
    let mut best: (u8, i64) = (b',', 0);
    for cand in candidates {
        let c = cand as char;
        let mut counts: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for line in &lines {
            let mut in_quotes = false;
            let mut count = 0usize;
            for ch in line.chars() {
                if ch == '"' {
                    in_quotes = !in_quotes;
                } else if ch == c && !in_quotes {
                    count += 1;
                }
            }
            if count > 0 {
                *counts.entry(count).or_insert(0) += 1;
            }
        }
        if let Some((&fields, &nlines)) = counts.iter().max_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0))) {
            let score = nlines as i64 * 1000 + fields as i64;
            if score > best.1 {
                best = (cand, score);
            }
        }
    }
    best.0
}

/// RFC 4180 records: quoted fields may hold separators, doubled quotes and
/// newlines; junk between a closing quote and the separator is kept.
fn parse_records(text: &str, sep: char) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut records = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let mut fields = Vec::new();
        loop {
            let mut field = String::new();
            if i < chars.len() && chars[i] == '"' {
                i += 1;
                while i < chars.len() {
                    if chars[i] == '"' {
                        if i + 1 < chars.len() && chars[i + 1] == '"' {
                            field.push('"');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    field.push(chars[i]);
                    i += 1;
                }
                while i < chars.len() && chars[i] != sep && chars[i] != '\n' && chars[i] != '\r' {
                    field.push(chars[i]);
                    i += 1;
                }
            } else {
                while i < chars.len() && chars[i] != sep && chars[i] != '\n' && chars[i] != '\r' {
                    field.push(chars[i]);
                    i += 1;
                }
            }
            if fields.len() < DELIM_COL_LIMIT {
                fields.push(field);
            }
            if i < chars.len() && chars[i] == sep {
                i += 1;
                if i >= chars.len() {
                    if fields.len() < DELIM_COL_LIMIT {
                        fields.push(String::new());
                    }
                    break;
                }
                continue;
            }
            if i < chars.len() && chars[i] == '\r' {
                i += 1;
            }
            if i < chars.len() && chars[i] == '\n' {
                i += 1;
            }
            break;
        }
        records.push(fields);
    }
    records
}

// ---------------- SQLite (read-only) ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqliteTableInfo {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlitePage {
    pub columns: Vec<GridColumn>,
    pub rows: Vec<Vec<GridValue>>,
    pub has_more: bool,
    pub warning: Option<String>,
}

fn open_readonly_db(path: &Path) -> Result<Connection, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut head = Vec::new();
    fs::File::open(path)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?
        .take(16)
        .read_to_end(&mut head)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if head.len() < 16 || &head[..] != b"SQLite format 3\0" {
        return Err("This file is not a SQLite database.".to_string());
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "This database is encrypted or damaged.".to_string())
}

/// Tables and views (names ≤1200 bytes, 500 cap), alphabetical.
pub fn preview_sqlite_tables(path: &Path) -> Result<Vec<SqliteTableInfo>, String> {
    let conn = open_readonly_db(path)?;
    let mut stmt = conn
        .prepare("SELECT name, type FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 500")
        .map_err(|_| "This database is encrypted or damaged.".to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(0)?;
            let kind: String = row.get(1)?;
            Ok(SqliteTableInfo { name, kind })
        })
        .map_err(|_| "This database is encrypted or damaged.".to_string())?;
    let mut out = Vec::new();
    for r in rows {
        let t = r.map_err(|_| "This database is encrypted or damaged.".to_string())?;
        if t.name.len() <= NAME_BYTE_LIMIT {
            out.push(t);
        }
        if out.len() >= TABLE_LIMIT {
            break;
        }
    }
    if out.is_empty() {
        return Err("This database has no tables.".to_string());
    }
    Ok(out)
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// One page (200 rows) of a table or view. The table name must match
/// sqlite_master exactly (never interpolated unchecked); the sort column must
/// match PRAGMA table_info. Values cap at 1MB of text each, 8MB per page.
pub fn preview_sqlite_rows(
    path: &Path,
    table: &str,
    offset: usize,
    sort_col: Option<&str>,
    ascending: bool,
) -> Result<SqlitePage, String> {
    if table.len() > NAME_BYTE_LIMIT || table.contains('\0') {
        return Err("Unknown table.".to_string());
    }
    let conn = open_readonly_db(path)?;
    let stored: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .ok();
    let Some(name) = stored else {
        return Err("Unknown table.".to_string());
    };
    let pragma = format!("PRAGMA table_info({})", quote_ident(&name));
    let mut cols: Vec<String> = Vec::new();
    {
        let mut stmt = conn.prepare(&pragma).map_err(|e| format!("This table couldn’t be read ({}).", e))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(|e| format!("This table couldn’t be read ({}).", e))?;
        for r in rows {
            if let Ok(c) = r {
                cols.push(c);
            }
            if cols.len() >= SHEET_COL_LIMIT {
                break;
            }
        }
    }
    if cols.is_empty() {
        return Err("This table has no columns.".to_string());
    }
    let order = match sort_col {
        Some(s) => {
            let found = cols.iter().find(|c| c.as_str() == s);
            match found {
                Some(c) => format!(" ORDER BY {} {}", quote_ident(c), if ascending { "ASC" } else { "DESC" }),
                None => return Err("Unknown column.".to_string()),
            }
        }
        None => String::new(),
    };
    let col_list = cols.iter().map(|c| quote_ident(c)).collect::<Vec<_>>().join(",");
    let sql = format!("SELECT {} FROM {}{} LIMIT {} OFFSET {}", col_list, quote_ident(&name), order, ROWS_PER_PAGE + 1, offset);
    let mut stmt = conn.prepare(&sql).map_err(|e| format!("This table couldn’t be read ({}).", e))?;
    let mut query = stmt.query([]).map_err(|e| format!("This table couldn’t be read ({}).", e))?;
    let mut rows: Vec<Vec<GridValue>> = Vec::new();
    let mut bytes_used = 0usize;
    let mut truncated = false;
    let mut got = 0usize;
    while let Some(row) = query.next().map_err(|e| format!("Reading stopped early ({}).", e))? {
        got += 1;
        if rows.len() >= ROWS_PER_PAGE {
            continue;
        }
        let mut out_row = Vec::with_capacity(cols.len());
        for i in 0..cols.len() {
            let value: rusqlite::types::Value = row.get(i).unwrap_or(rusqlite::types::Value::Null);
            out_row.push(sqlite_value(value));
        }
        bytes_used += out_row.iter().map(|c| c.display_len()).sum::<usize>();
        if bytes_used > PAGE_BYTE_LIMIT && !rows.is_empty() {
            truncated = true;
            break;
        }
        rows.push(out_row);
    }
    let has_more = got > rows.len();
    let columns: Vec<GridColumn> = cols
        .into_iter()
        .enumerate()
        .map(|(i, title)| GridColumn { title, is_numeric: detect_numeric(&rows, i) })
        .collect();
    Ok(SqlitePage {
        columns,
        rows,
        has_more,
        warning: truncated.then(|| "This selection is too large to preview or copy here.".to_string()),
    })
}

fn sqlite_value(v: rusqlite::types::Value) -> GridValue {
    use rusqlite::types::Value::*;
    match v {
        Null => GridValue::null(),
        Integer(i) => GridValue::text(i.to_string()),
        Real(f) => GridValue::text(format!("{}", f)),
        Text(s) => GridValue::text(truncate_str(&s, 1024 * 1024)),
        Blob(b) => GridValue::blob(b.len() as u64),
    }
}

fn truncate_str(s: &str, cap: usize) -> String {
    if s.len() <= cap {
        return s.to_string();
    }
    let mut end = cap;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

// ---------------- Workbooks (XLSX/XLSM/ODS, saved values only) ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkbookInfo {
    pub sheets: Vec<String>,
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkbookPage {
    pub columns: Vec<GridColumn>,
    pub rows: Vec<Vec<GridValue>>,
    pub has_more: bool,
}

/// Spreadsheet column title: 0→A … 25→Z, 26→AA (upstream SpreadsheetColumn).
pub fn spreadsheet_col_title(index: usize) -> String {
    let mut value = index + 1;
    let mut out = String::new();
    while value > 0 {
        value -= 1;
        out.insert(0, (b'A' + (value % 26) as u8) as char);
        value /= 26;
    }
    out
}

fn workbook_kind(path: &Path) -> Result<&'static str, String> {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if name.ends_with(".xlsx") || name.ends_with(".xlsm") {
        Ok("xlsx")
    } else if name.ends_with(".ods") {
        Ok("ods")
    } else {
        Err("This workbook format isn’t supported for preview.".to_string())
    }
}

/// Read one zip member with traversal/entry-count/size guards.
fn zip_member(path: &Path, want: &str, cap: u64) -> Result<Vec<u8>, String> {
    use crate::archive::validate_member_path;
    let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "This workbook is damaged.".to_string())?;
    if zip.len() > ZIP_ENTRY_LIMIT {
        return Err("This workbook is too large to preview.".to_string());
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut found = false;
    for i in 0..zip.len() {
        let raw = zip.by_index(i).map_err(|_| "This workbook is damaged.".to_string())?.name().to_string();
        let clean = validate_member_path(&raw).map_err(|_| "This workbook is damaged.".to_string())?;
        if !seen.insert(clean.clone()) {
            return Err("This workbook is damaged.".to_string());
        }
        if clean == want {
            found = true;
        }
    }
    if !found {
        return Err("This workbook is damaged.".to_string());
    }
    // Re-open for the read (borrow-safe; entries were validated above).
    let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "This workbook is damaged.".to_string())?;
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| "This workbook is damaged.".to_string())?;
        let raw = f.name().to_string();
        if validate_member_path(&raw).as_deref() == Ok(want) {
            let mut buf = Vec::new();
            f.take(cap + 1)
                .read_to_end(&mut buf)
                .map_err(|_| "This workbook is damaged.".to_string())?;
            if buf.len() as u64 > cap {
                return Err("This workbook is too large to preview.".to_string());
            }
            return Ok(buf);
        }
    }
    Err("This workbook is damaged.".to_string())
}

pub fn preview_workbook_sheets(path: &Path) -> Result<WorkbookInfo, String> {
    match workbook_kind(path)? {
        "xlsx" => {
            let wb = zip_member(path, "xl/workbook.xml", SHEET_XML_LIMIT)?;
            let rels = zip_member(path, "xl/_rels/workbook.xml.rels", SHEET_XML_LIMIT).unwrap_or_default();
            let sheets = xlsx_sheet_list(&wb, &rels)?;
            if sheets.is_empty() {
                return Err("This workbook has no worksheets.".to_string());
            }
            Ok(WorkbookInfo { sheets: sheets.into_iter().map(|(n, _)| n).collect(), format: "XLSX".into() })
        }
        _ => {
            let content = zip_member(path, "content.xml", SHEET_XML_LIMIT)?;
            let sheets = ods_sheet_list(&content)?;
            if sheets.is_empty() {
                return Err("This workbook has no worksheets.".to_string());
            }
            Ok(WorkbookInfo { sheets, format: "ODS".into() })
        }
    }
}

pub fn preview_workbook_page(path: &Path, sheet: usize, page: usize) -> Result<WorkbookPage, String> {
    let cells: Vec<(usize, usize, String)> = match workbook_kind(path)? {
        "xlsx" => {
            let wb = zip_member(path, "xl/workbook.xml", SHEET_XML_LIMIT)?;
            let rels = zip_member(path, "xl/_rels/workbook.xml.rels", SHEET_XML_LIMIT).unwrap_or_default();
            let sheets = xlsx_sheet_list(&wb, &rels)?;
            let (_, target) = sheets.get(sheet).ok_or_else(|| "Unknown worksheet.".to_string())?;
            let shared = zip_member(path, "xl/sharedStrings.xml", SHEET_XML_LIMIT).unwrap_or_default();
            let strings = if shared.is_empty() { Vec::new() } else { xlsx_shared_strings(&shared)? };
            let data = zip_member(path, target, SHEET_XML_LIMIT)?;
            xlsx_sheet_cells(&data, &strings)?
        }
        _ => {
            let content = zip_member(path, "content.xml", SHEET_XML_LIMIT)?;
            ods_sheet_cells(&content, sheet)?
        }
    };
    let start_row = page * ROWS_PER_PAGE;
    let end_row = start_row + ROWS_PER_PAGE;
    let max_col = cells.iter().map(|(_, c, _)| *c).max().unwrap_or(0).min(SHEET_COL_LIMIT - 1);
    let max_row = cells.iter().map(|(r, _, _)| *r).max().unwrap_or(0);
    let mut grid: Vec<Vec<String>> = vec![vec![String::new(); max_col + 1]; ROWS_PER_PAGE.min(max_row.saturating_sub(start_row) + 1)];
    for (r, c, v) in cells {
        if r < start_row || r >= end_row || c > max_col {
            continue;
        }
        if let Some(row) = grid.get_mut(r - start_row) {
            if let Some(cell) = row.get_mut(c) {
                *cell = truncate_str(&v, 256 * 1024);
            }
        }
    }
    // Drop trailing all-empty rows so short sheets don't pad 200 blanks.
    while grid.last().map(|r| r.iter().all(|c| c.is_empty())).unwrap_or(false) {
        grid.pop();
    }
    let rows: Vec<Vec<GridValue>> = grid
        .into_iter()
        .map(|r| r.into_iter().map(GridValue::text).collect())
        .collect();
    let columns: Vec<GridColumn> = (0..=max_col)
        .map(|i| GridColumn { title: spreadsheet_col_title(i), is_numeric: detect_numeric(&rows, i) })
        .collect();
    Ok(WorkbookPage { columns, rows, has_more: max_row >= end_row })
}

// ---------- minimal XML scanning (quick-xml, UTF-8 parts only) ----------

use quick_xml::{Reader, events::Event};

fn xml_reader(xml: &[u8]) -> Result<Reader<&[u8]>, String> {
    if std::str::from_utf8(xml).is_err() {
        return Err("This workbook uses an encoding this preview can’t read.".to_string());
    }
    let reader = Reader::from_reader(xml);
    // No trim_text: spaces around entity references are significant, and text
    // is only collected inside value elements anyway.
    Ok(reader)
}

/// Append an entity reference: the five predefined ones, numeric character
/// references, anything else kept literal (lenient: a preview beats a refusal).
fn push_ref(target: &mut String, e: &quick_xml::events::BytesRef) {
    let name: &str = e.as_ref();
    let ch = match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => e.resolve_char_ref().unwrap_or(None),
    };
    match ch {
        Some(c) => target.push(c),
        None => {
            target.push('&');
            target.push_str(name);
            target.push(';');
        }
    }
}

fn attr_value(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
    for attr in e.attributes() {
        let attr = attr.ok()?;
        if attr.key.as_ref() == key {
            return attr.normalized_value(quick_xml::XmlVersion::Explicit1_0).ok().map(|s| s.into_owned());
        }
    }
    None
}

/// workbook.xml + rels → [(sheet name, sheet part path)].
fn xlsx_sheet_list(workbook: &[u8], rels: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut targets: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if !rels.is_empty() {
        let mut reader = xml_reader(rels)?;
        loop {
            match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
                Event::Empty(e) | Event::Start(e) => {
                    if e.name().as_ref() == "Relationship" {
                        if let (Some(id), Some(kind), Some(target)) =
                            (attr_value(&e, "Id"), attr_value(&e, "Type"), attr_value(&e, "Target"))
                        {
                            if kind.rsplit('/').next() == Some("worksheet") && target.len() <= 4096 {
                                targets.insert(id, format!("xl/{}", target.trim_start_matches('/')));
                            }
                        }
                        if targets.len() > 2000 {
                            return Err("This workbook is too large to preview.".to_string());
                        }
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    let mut sheets = Vec::new();
    let mut reader = xml_reader(workbook)?;
    loop {
        match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
            Event::Empty(e) | Event::Start(e) => {
                if e.name().as_ref() == "sheet" {
                    if let (Some(name), Some(id)) = (attr_value(&e, "name"), attr_value(&e, "r:id")) {
                        if name.is_empty() || name.len() > 1024 {
                            return Err("This workbook is damaged.".to_string());
                        }
                        if let Some(target) = targets.get(&id).cloned().or_else(|| {
                            // Some writers skip rels for sheet1: conventional path.
                            (id == "rId1").then(|| "xl/worksheets/sheet1.xml".to_string())
                        }) {
                            sheets.push((name, target));
                        }
                        if sheets.len() > SHEET_LIMIT {
                            return Err("This workbook is too large to preview.".to_string());
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(sheets)
}

fn xlsx_shared_strings(xml: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut reader = xml_reader(xml)?;
    let mut current: Option<String> = None;
    let mut in_t = false;
    loop {
        match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "si" => current = Some(String::new()),
                "t" => in_t = current.is_some(),
                _ => {}
            },
            Event::Text(e) => {
                if in_t {
                    if let Some(s) = current.as_mut() {
                        s.push_str(&e.xml_content(quick_xml::XmlVersion::Explicit1_0));
                    }
                }
            }
            Event::GeneralRef(e) => {
                if in_t {
                    if let Some(s) = current.as_mut() {
                        push_ref(s, &e);
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "t" => in_t = false,
                "si" => {
                    if let Some(s) = current.take() {
                        out.push(s);
                    }
                    if out.len() > 200_000 {
                        return Err("This workbook is too large to preview.".to_string());
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

fn col_letters_to_index(letters: &str) -> Option<usize> {
    if letters.is_empty() || letters.len() > 4 || !letters.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut idx = 0usize;
    for b in letters.bytes() {
        idx = idx * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1;
    }
    idx.checked_sub(1)
}

fn cell_addr(addr: &str) -> Option<(usize, usize)> {
    let split = addr.find(|c: char| c.is_ascii_digit())?;
    let col = col_letters_to_index(&addr[..split])?;
    let row: usize = addr[split..].parse().ok()?;
    if row == 0 || row > 1_048_576 {
        return None;
    }
    Some((row - 1, col))
}

/// sheet XML → (row, col, displayed value). Saved values only: shared and
/// inline strings, numbers as stored, booleans as TRUE/FALSE, errors as-is.
fn xlsx_sheet_cells(xml: &[u8], shared: &[String]) -> Result<Vec<(usize, usize, String)>, String> {
    let mut out = Vec::new();
    let mut reader = xml_reader(xml)?;
    let mut cell: Option<(usize, usize, String, bool)> = None; // (row, col, type, in_v_or_t)
    let mut buf = String::new();
    let mut count = 0usize;
    loop {
        match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "c" => {
                    let r = attr_value(&e, "r").unwrap_or_default();
                    let t = attr_value(&e, "t").unwrap_or_default();
                    if let Some((row, col)) = cell_addr(&r) {
                        cell = Some((row, col, t, false));
                        buf.clear();
                    }
                }
                "v" | "t" => {
                    if let Some(c) = cell.as_mut() {
                        c.3 = true;
                    }
                }
                _ => {}
            },
            Event::Text(e) => {
                if cell.as_ref().map(|c| c.3).unwrap_or(false) {
                    buf.push_str(&e.xml_content(quick_xml::XmlVersion::Explicit1_0));
                }
            }
            Event::GeneralRef(e) => {
                if cell.as_ref().map(|c| c.3).unwrap_or(false) {
                    push_ref(&mut buf, &e);
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "v" | "t" => {
                    if let Some(c) = cell.as_mut() {
                        c.3 = false;
                    }
                }
                "c" => {
                    if let Some((row, col, t, _)) = cell.take() {
                        let value = match t.as_str() {
                            "s" => buf.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(),
                            "b" => {
                                if buf.trim() == "1" { "TRUE".into() } else { "FALSE".into() }
                            }
                            _ => buf.clone(),
                        };
                        out.push((row, col, value));
                        count += 1;
                        if count > 200_000 {
                            return Err("This worksheet is too large to preview.".to_string());
                        }
                    }
                    buf.clear();
                }
                _ => {}
            },
            Event::Empty(e) => {
                if e.name().as_ref() == "c" {
                    // Empty cell element: no value, still counts for shape? No — skip.
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

fn ods_sheet_list(content: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut reader = xml_reader(content)?;
    loop {
        match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
            Event::Empty(e) | Event::Start(e) => {
                if e.name().as_ref() == "table:table" {
                    if let Some(name) = attr_value(&e, "table:name") {
                        if name.len() <= 1024 {
                            out.push(name);
                        }
                        if out.len() > SHEET_LIMIT {
                            return Err("This workbook is too large to preview.".to_string());
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

/// content.xml table #sheet → cells. Repeated rows/cells expand within caps.
/// Covered cells (merge continuations) read as empty.
fn ods_sheet_cells(xml: &[u8], sheet: usize) -> Result<Vec<(usize, usize, String)>, String> {
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut reader = xml_reader(xml)?;
    let mut table_idx = 0usize;
    let mut in_table = false;
    let mut row_idx = 0usize;
    let mut row_repeat = 1usize;
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_text = String::new();
    let mut cell_value: Option<String> = None;
    let mut cell_repeat = 1usize;
    let mut in_p = false;
    let mut count = 0usize;
    macro_rules! push_cell {
        () => {
            let v = cell_value.take().unwrap_or_else(|| cell_text.clone());
            for _ in 0..cell_repeat.min(16_384) {
                row_cells.push(v.clone());
                count += 1;
                if count > 200_000 {
                    return Err("This worksheet is too large to preview.".to_string());
                }
            }
            cell_text.clear();
            cell_value = None;
            cell_repeat = 1;
        };
    }
    macro_rules! push_row {
        () => {
            for _ in 0..row_repeat.min(1_048_576) {
                if row_idx > 1_048_576 {
                    return Err("This worksheet is too large to preview.".to_string());
                }
                for (c, v) in row_cells.iter().enumerate() {
                    if c <= 16_384 {
                        out.push((row_idx, c, v.clone()));
                    }
                }
                row_idx += 1;
            }
            row_cells.clear();
            row_repeat = 1;
        };
    }
    loop {
        match reader.read_event().map_err(|_| "This workbook is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "table:table" => {
                    in_table = table_idx == sheet;
                    if in_table {
                        row_idx = 0;
                    }
                    table_idx += 1;
                }
                "table:table-row" => {
                    if in_table {
                        row_repeat = attr_value(&e, "table:number-rows-repeated").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                        row_cells.clear();
                    }
                }
                "table:table-cell" => {
                    if in_table {
                        cell_text.clear();
                        cell_repeat = attr_value(&e, "table:number-columns-repeated").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                        let vtype = attr_value(&e, "office:value-type").unwrap_or_default();
                        cell_value = match vtype.as_str() {
                            "float" | "percentage" | "currency" => attr_value(&e, "office:value"),
                            "date" => attr_value(&e, "office:date-value"),
                            "time" => attr_value(&e, "office:time-value"),
                            "boolean" => attr_value(&e, "office:boolean-value").map(|b| if b == "true" { "TRUE".into() } else { "FALSE".into() }),
                            _ => None,
                        };
                    }
                }
                "table:covered-table-cell" => {
                    if in_table {
                        cell_text.clear();
                        cell_value = Some(String::new());
                        cell_repeat = attr_value(&e, "table:number-columns-repeated").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                    }
                }
                "text:p" => {
                    if in_table && !cell_text.is_empty() {
                        cell_text.push('\n');
                    }
                    in_p = in_table;
                }
                _ => {}
            },
            Event::Empty(e) => match e.name().as_ref() {
                "table:table-cell" | "table:covered-table-cell" => {
                    if in_table {
                        cell_text.clear();
                        cell_value = None;
                        cell_repeat = attr_value(&e, "table:number-columns-repeated").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                        push_cell!();
                    }
                }
                "table:table-row" => {
                    if in_table {
                        row_repeat = attr_value(&e, "table:number-rows-repeated").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                        row_cells.clear();
                        push_row!();
                    }
                }
                "table:table" => {
                    if table_idx == sheet {
                        return Ok(out);
                    }
                    table_idx += 1;
                }
                _ => {}
            },
            Event::Text(e) => {
                if in_p && in_table {
                    cell_text.push_str(&e.xml_content(quick_xml::XmlVersion::Explicit1_0));
                }
            }
            Event::GeneralRef(e) => {
                if in_p && in_table {
                    push_ref(&mut cell_text, &e);
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "table:table" => {
                    if in_table {
                        return Ok(out);
                    }
                }
                "table:table-row" => {
                    if in_table {
                        push_row!();
                    }
                }
                "table:table-cell" | "table:covered-table-cell" => {
                    if in_table {
                        push_cell!();
                    }
                }
                "text:p" => in_p = false,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if table_idx <= sheet {
        return Err("Unknown worksheet.".to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("superfiles-grid-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn grid_number_shapes() {
        for yes in ["1", "-1", "+1", "1.5", "1,000", "1,000.50", "1.000,50", "1,5", "$12", "€3.5", "50%", "1e3", "1E-2", "1_000", "1 000", "'99"] {
            assert!(is_grid_number(yes), "{}", yes);
        }
        for no in ["", "abc", "12.34.56", "1e", "e5", "--1", "$", "%", "12a", "0x10", &"9".repeat(200)] {
            assert!(!is_grid_number(no), "{}", no);
        }
    }

    #[test]
    fn numeric_detection_needs_ninety_percent() {
        let t = |s: &str| GridValue::text(s.to_string());
        let rows: Vec<Vec<GridValue>> = (0..10).map(|i| vec![t(&i.to_string())]).collect();
        assert!(detect_numeric(&rows, 0));
        let rows = vec![vec![t("1")], vec![t("x")]];
        assert!(!detect_numeric(&rows, 0));
        let rows: Vec<Vec<GridValue>> = vec![vec![GridValue::null()], vec![t("5")]];
        assert!(detect_numeric(&rows, 0));
        let rows: Vec<Vec<GridValue>> = vec![vec![t("")]];
        assert!(!detect_numeric(&rows, 0));
    }

    #[test]
    fn col_titles_excel_style() {
        assert_eq!(spreadsheet_col_title(0), "A");
        assert_eq!(spreadsheet_col_title(25), "Z");
        assert_eq!(spreadsheet_col_title(26), "AA");
        assert_eq!(spreadsheet_col_title(27), "AB");
        assert_eq!(spreadsheet_col_title(255), "IV");
    }

    #[test]
    fn delimited_comma_quotes_and_paging() {
        let root = temp_root("csv");
        let p = root.join("a.csv");
        let mut body = String::from("name,note,age\n");
        body.push_str("ann,\"says \"\"hi\"\", ok\",30\n");
        body.push_str("bob,\"line1\nline2\",25\n");
        body.push_str("cat,Mr. X!junk,7\n");
        for i in 0..10 {
            body.push_str(&format!("f{},n{},30\n", i, i));
        }
        fs::write(&p, body).unwrap();
        let page = preview_delimited(&p, 0).unwrap();
        assert_eq!(page.separator, ",");
        assert_eq!(page.columns.iter().map(|c| c.title.clone()).collect::<Vec<_>>(), vec!["name", "note", "age"]);
        assert!(page.columns[2].is_numeric);
        assert!(!page.columns[0].is_numeric);
        assert_eq!(page.rows[0][1].v.as_deref(), Some("says \"hi\", ok"));
        assert_eq!(page.rows[1][1].v.as_deref(), Some("line1\nline2"));
        assert_eq!(page.rows[2][1].v.as_deref(), Some("Mr. X!junk"));
        assert_eq!(page.total_rows, 13);
        assert!(!page.has_more);
        let page2 = preview_delimited(&p, 10).unwrap();
        assert_eq!(page2.rows.len(), 3);
        assert_eq!(page2.rows[0][0].v.as_deref(), Some("f7"));
        assert!(!page2.has_more);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delimited_sniffs_tab_semicolon_pipe_and_bom() {
        let root = temp_root("sniff");
        for (name, content, want) in [
            ("t.tsv", "a\tb\n1\t2\n", "tab"),
            ("s.csv", "a;b\n1;2\n", ";"),
            ("p.psv", "a|b\n1|2\n", "|"),
        ] {
            let p = root.join(name);
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(content.as_bytes());
            fs::write(&p, bytes).unwrap();
            let page = preview_delimited(&p, 0).unwrap();
            assert_eq!(page.separator, want, "{}", name);
            assert_eq!(page.columns.len(), 2);
            assert_eq!(page.rows[0][0].v.as_deref(), Some("1"));
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delimited_rejects_binary_and_empty() {
        let root = temp_root("bin");
        let p = root.join("b.csv");
        fs::write(&p, [b'a', b',', 0, b'b', b'\n']).unwrap();
        assert!(preview_delimited(&p, 0).unwrap_err().contains("not text"));
        let e = root.join("e.csv");
        fs::write(&e, "").unwrap();
        assert!(preview_delimited(&e, 0).unwrap_err().contains("empty"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delimited_cp1252_fallback() {
        let root = temp_root("cp");
        let p = root.join("c.csv");
        fs::write(&p, [b'h', b'\n', 0xE9, b'\n']).unwrap(); // é in cp1252, invalid UTF-8 alone
        let page = preview_delimited(&p, 0).unwrap();
        assert_eq!(page.rows[0][0].v.as_deref(), Some("é"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delimited_column_cap() {
        let root = temp_root("wide");
        let p = root.join("w.csv");
        let header: Vec<String> = (0..400).map(|i| format!("c{}", i)).collect();
        fs::write(&p, header.join(",") + "\n" + &header.join(",") + "\n").unwrap();
        let page = preview_delimited(&p, 0).unwrap();
        assert_eq!(page.columns.len(), 300);
        let _ = fs::remove_dir_all(&root);
    }

    fn make_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE users(id INTEGER PRIMARY KEY, name TEXT, score REAL, data BLOB, nick TEXT);
             INSERT INTO users VALUES (1, 'ann', 9.5, x'0102', NULL);
             INSERT INTO users VALUES (2, 'bob', 7.0, NULL, 'bobby');
             INSERT INTO users VALUES (3, 'cat', 8.25, NULL, NULL);
             CREATE VIEW big AS SELECT * FROM users WHERE id > 1;",
        )
        .unwrap();
    }

    #[test]
    fn sqlite_tables_and_rows() {
        let root = temp_root("db");
        let p = root.join("t.db");
        make_db(&p);
        let tables = preview_sqlite_tables(&p).unwrap();
        assert_eq!(tables.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), vec!["big", "users"]);
        assert_eq!(tables[0].kind, "view");
        let page = preview_sqlite_rows(&p, "users", 0, None, true).unwrap();
        assert_eq!(page.columns.len(), 5);
        assert!(page.columns[0].is_numeric);
        assert_eq!(page.rows.len(), 3);
        assert_eq!(page.rows[0][1].v.as_deref(), Some("ann"));
        assert_eq!(page.rows[0][4].t, "null");
        assert_eq!(page.rows[0][3].t, "blob");
        assert_eq!(page.rows[0][3].n, Some(2));
        assert!(!page.has_more);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sqlite_sort_search_paging_and_injection() {
        let root = temp_root("db2");
        let p = root.join("t.db");
        make_db(&p);
        let asc = preview_sqlite_rows(&p, "users", 0, Some("score"), true).unwrap();
        assert_eq!(asc.rows[0][1].v.as_deref(), Some("bob"));
        let desc = preview_sqlite_rows(&p, "users", 0, Some("score"), false).unwrap();
        assert_eq!(desc.rows[0][1].v.as_deref(), Some("ann"));
        let p2 = preview_sqlite_rows(&p, "users", 2, None, true).unwrap();
        assert_eq!(p2.rows.len(), 1);
        assert!(!p2.has_more);
        let err = preview_sqlite_rows(&p, "users\" OR 1=1 --", 0, None, true).unwrap_err();
        assert!(err.contains("Unknown table"), "{}", err);
        let err = preview_sqlite_rows(&p, "users", 0, Some("nope"), true).unwrap_err();
        assert!(err.contains("Unknown column"), "{}", err);
        let err = preview_sqlite_rows(&p, "nope", 0, None, true).unwrap_err();
        assert!(err.contains("Unknown table"), "{}", err);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sqlite_rejects_non_db() {
        let root = temp_root("db3");
        let p = root.join("t.db");
        fs::write(&p, "definitely not a database file, just text........").unwrap();
        assert!(preview_sqlite_tables(&p).unwrap_err().contains("not a SQLite"));
        let e = root.join("empty.db");
        fs::write(&e, "").unwrap();
        assert!(preview_sqlite_tables(&e).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    fn write_zip(path: &Path, members: &[(&str, &str)]) {
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, content) in members {
            z.start_file(*name, opts).unwrap();
            z.write_all(content.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    const XLSX_WORKBOOK: &str = r#"<?xml version="1.0"?><workbook xmlns="http://x" xmlns:r="http://r"><sheets><sheet name="First" sheetId="1" r:id="rId1"/><sheet name="Second" sheetId="2" r:id="rId2"/></sheets></workbook>"#;
    const XLSX_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://r"><Relationship Id="rId1" Type="http://x/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://x/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#;
    const XLSX_SHARED: &str = r#"<?xml version="1.0"?><sst xmlns="http://x"><si><t>Hello</t></si><si><t>Fish &amp; Chips</t></si></sst>"#;
    const XLSX_SHEET1: &str = r#"<?xml version="1.0"?><worksheet xmlns="http://x"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>42</v></c><c r="C1" t="b"><v>1</v></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>inline</t></is></c><c r="B2" t="s"><v>1</v></c></row></sheetData></worksheet>"#;
    const XLSX_SHEET2: &str = r#"<?xml version="1.0"?><worksheet xmlns="http://x"><sheetData><row r="1"><c r="A1"><v>7</v></c></row></sheetData></worksheet>"#;

    #[test]
    fn xlsx_sheets_and_cells() {
        let root = temp_root("xlsx");
        let p = root.join("w.xlsx");
        write_zip(&p, &[
            ("xl/workbook.xml", XLSX_WORKBOOK),
            ("xl/_rels/workbook.xml.rels", XLSX_RELS),
            ("xl/sharedStrings.xml", XLSX_SHARED),
            ("xl/worksheets/sheet1.xml", XLSX_SHEET1),
            ("xl/worksheets/sheet2.xml", XLSX_SHEET2),
        ]);
        let info = preview_workbook_sheets(&p).unwrap();
        assert_eq!(info.sheets, vec!["First", "Second"]);
        assert_eq!(info.format, "XLSX");
        let page = preview_workbook_page(&p, 0, 0).unwrap();
        assert_eq!(page.columns.iter().map(|c| c.title.clone()).collect::<Vec<_>>(), vec!["A", "B", "C"]);
        // B mixes "42" and "Fish & Chips": correctly not numeric.
        assert!(!page.columns[1].is_numeric);
        let v = |r: usize, c: usize| page.rows[r][c].v.clone().unwrap();
        assert_eq!(v(0, 0), "Hello");
        assert_eq!(v(0, 1), "42");
        assert_eq!(v(0, 2), "TRUE");
        assert_eq!(v(1, 0), "inline");
        assert_eq!(v(1, 1), "Fish & Chips");
        assert!(!page.has_more);
        let p2 = preview_workbook_page(&p, 1, 0).unwrap();
        assert_eq!(p2.rows[0][0].v.as_deref(), Some("7"));
        assert!(preview_workbook_page(&p, 9, 0).unwrap_err().contains("Unknown worksheet"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn xlsx_rejects_damaged() {
        let root = temp_root("xlsx2");
        let p = root.join("w.xlsx");
        fs::write(&p, "not a zip").unwrap();
        assert!(preview_workbook_sheets(&p).unwrap_err().contains("damaged"));
        let q = root.join("q.xlsx");
        write_zip(&q, &[("xl/workbook.xml", XLSX_WORKBOOK)]);
        // No rels: only the conventional rId1 sheet resolves.
        assert_eq!(preview_workbook_sheets(&q).unwrap().sheets, vec!["First"]);
        let r = root.join("r.xlsx");
        write_zip(&r, &[(
            "xl/workbook.xml",
            r#"<?xml version="1.0"?><workbook xmlns="http://x"><sheets></sheets></workbook>"#,
        )]);
        assert!(preview_workbook_sheets(&r).unwrap_err().contains("no worksheets"));
        let _ = fs::remove_dir_all(&root);
    }

    const ODS_CONTENT: &str = r#"<?xml version="1.0"?><office:document-content xmlns:office="http://o" xmlns:table="http://t" xmlns:text="http://x"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row><table:table-cell office:value-type="string"><text:p>Name</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="3.5"><text:p>3.5</text:p></table:table-cell><table:table-cell office:value-type="boolean" office:boolean-value="true"><text:p>TRUE</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:number-columns-repeated="2"><text:p>rep</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#;

    #[test]
    fn ods_sheets_and_cells() {
        let root = temp_root("ods");
        let p = root.join("w.ods");
        write_zip(&p, &[("content.xml", ODS_CONTENT)]);
        let info = preview_workbook_sheets(&p).unwrap();
        assert_eq!(info.sheets, vec!["Sheet1"]);
        assert_eq!(info.format, "ODS");
        let page = preview_workbook_page(&p, 0, 0).unwrap();
        assert_eq!(page.columns.len(), 3);
        let v = |r: usize, c: usize| page.rows[r][c].v.clone().unwrap();
        assert_eq!(v(0, 0), "Name");
        assert_eq!(v(0, 1), "3.5");
        assert_eq!(v(0, 2), "TRUE");
        assert_eq!(v(1, 0), "rep");
        assert_eq!(v(1, 1), "rep");
        assert!(!page.has_more);
        let _ = fs::remove_dir_all(&root);
    }
}
