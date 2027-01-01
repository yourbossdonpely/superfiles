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

//! NumPy / SafeTensors / GGUF header preview (GitHub #47, upstream
//! `MLHeaderMetadata` port). Header-only reads: SafeTensors JSON header
//! (≤4 MiB, ≤5000 tensors), GGUF v2/v3 metadata + tensor infos (≤8 MiB
//! head read), NPY v1/v2/v3 header (≤32 KiB) + bounded sample values.
//! Nothing here decodes tensor data beyond the NPY samples.

use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct MlTensor {
    pub name: String,
    pub shape: Vec<i64>,
    pub dtype: String,
    pub parameters: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MlSummary {
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_parameters: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape_description: Option<String>,
    pub tensors: Vec<MlTensor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
}

fn read_prefix(path: &Path, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; limit];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(buf)
}

fn one_line(s: &str) -> String {
    s.chars().take(256).filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}

fn cleaned(s: Option<String>) -> Option<String> {
    s.map(|x| one_line(&x)).filter(|x| !x.is_empty())
}

fn parameter_count(shape: &[i64]) -> i64 {
    if shape.is_empty() {
        return 1;
    }
    let mut product: i64 = 1;
    for &dim in shape {
        if dim < 0 {
            return 0;
        }
        match product.checked_mul(dim) {
            Some(v) => product = v,
            None => return i64::MAX,
        }
    }
    product
}

fn normalized_dtype(raw: &str) -> String {
    match raw.to_uppercase().as_str() {
        "F16" => "FP16".into(),
        "BF16" => "BF16".into(),
        "F32" => "FP32".into(),
        "F64" => "FP64".into(),
        "I8" | "U8" => "INT8".into(),
        "I16" | "U16" => "INT16".into(),
        "I32" | "U32" => "INT32".into(),
        "I64" | "U64" => "INT64".into(),
        "F8_E4M3" | "F8_E5M2" => "FP8".into(),
        "BOOL" => "BOOL".into(),
        other => other.to_string(),
    }
}

fn ggml_type_name(code: u32) -> String {
    match code {
        0 => "FP32".into(),
        1 => "FP16".into(),
        2 => "Q4_0".into(),
        3 => "Q4_1".into(),
        6 => "Q5_0".into(),
        7 => "Q5_1".into(),
        8 => "Q8_0".into(),
        9 => "Q8_1".into(),
        10 => "Q2_K".into(),
        11 => "Q3_K".into(),
        12 => "Q4_K".into(),
        13 => "Q5_K".into(),
        14 => "Q6_K".into(),
        15 => "Q8_K".into(),
        30 => "BF16".into(),
        other => format!("Type {}", other),
    }
}

fn gguf_file_type_name(code: u32) -> Option<String> {
    match code {
        0 => Some("FP32".into()),
        1 => Some("FP16".into()),
        2 => Some("Q4_0".into()),
        3 => Some("Q4_1".into()),
        7 => Some("Q8_0".into()),
        10 => Some("Q2_K".into()),
        12 => Some("Q3_K_M".into()),
        15 => Some("Q4_K_M".into()),
        17 => Some("Q5_K_M".into()),
        18 => Some("Q6_K".into()),
        32 => Some("BF16".into()),
        _ => None,
    }
}

fn numpy_dtype_name(descr: &str) -> String {
    let core = descr.trim_matches(|c| matches!(c, '<' | '>' | '|' | '='));
    match core {
        "f2" => "float16".into(),
        "f4" => "float32".into(),
        "f8" => "float64".into(),
        "i1" => "int8".into(),
        "i2" => "int16".into(),
        "i4" => "int32".into(),
        "i8" => "int64".into(),
        "u1" => "uint8".into(),
        "u2" => "uint16".into(),
        "u4" => "uint32".into(),
        "u8" => "uint64".into(),
        "b1" => "bool".into(),
        _ => descr.to_string(),
    }
}

pub fn read_ml_summary(path: &str) -> Result<MlSummary, String> {
    let p = Path::new(path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let found = match ext.as_str() {
        "safetensors" => read_safetensors(p),
        "gguf" => read_gguf(p),
        "npy" => read_npy(p),
        _ => None,
    };
    found.ok_or_else(|| "Could not read this file's header.".to_string())
}

fn read_safetensors(path: &Path) -> Option<MlSummary> {
    let head = read_prefix(path, 8)?;
    if head.len() != 8 {
        return None;
    }
    let header_len = u64::from_le_bytes(head[..8].try_into().ok()?) as usize;
    if header_len == 0 || header_len > 4 * 1024 * 1024 {
        return None;
    }
    let full = read_prefix(path, 8 + header_len)?;
    if full.len() != 8 + header_len {
        return None;
    }
    parse_safetensors_header(&full[8..])
}

pub fn parse_safetensors_header(json: &[u8]) -> Option<MlSummary> {
    let root: serde_json::Value = serde_json::from_slice(json).ok()?;
    let obj = root.as_object()?;
    let (mut model_name, mut architecture) = (None, None);
    if let Some(meta) = obj.get("__metadata__").and_then(|m| m.as_object()) {
        let pick = |keys: &[&str]| keys.iter().find_map(|k| meta.get(*k).and_then(|v| v.as_str()).map(|s| s.to_string()));
        model_name = cleaned(pick(&["modelspec.title", "model_name", "name"]));
        architecture = cleaned(pick(&["modelspec.architecture", "architecture"]));
    }
    let mut tensors: Vec<MlTensor> = Vec::new();
    let mut dtype_counts: HashMap<String, i64> = HashMap::new();
    let mut total_params: i64 = 0;
    let mut keys: Vec<&String> = obj.keys().collect();
    keys.sort();
    for key in keys {
        if key == "__metadata__" || tensors.len() >= 5000 {
            continue;
        }
        let Some(info) = obj.get(key).and_then(|v| v.as_object()) else { continue };
        let (Some(dtype_raw), Some(shape_raw)) = (
            info.get("dtype").and_then(|v| v.as_str()),
            info.get("shape").and_then(|v| v.as_array()),
        ) else {
            continue;
        };
        let mut shape: Vec<i64> = Vec::new();
        let mut ok = true;
        for d in shape_raw {
            match d.as_i64().filter(|v| *v >= 0 && *v <= i32::MAX as i64) {
                Some(v) => shape.push(v),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || shape.len() != shape_raw.len() || shape.len() > 16 {
            continue;
        }
        let params = parameter_count(&shape);
        let dtype = normalized_dtype(dtype_raw);
        total_params = total_params.saturating_add(params);
        *dtype_counts.entry(dtype.clone()).or_default() += params.max(1);
        tensors.push(MlTensor { name: one_line(key), shape, dtype, parameters: params });
    }
    if tensors.is_empty() {
        return None;
    }
    let precision = dtype_counts.iter().max_by_key(|(_, v)| *v).map(|(k, _)| k.clone());
    Some(MlSummary {
        format: "SafeTensors".into(),
        model_name,
        architecture,
        precision,
        total_parameters: (total_params > 0).then_some(total_params),
        shape_description: None,
        tensors,
        samples: Vec::new(),
    })
}

struct Cursor<'a> {
    data: &'a [u8],
    off: usize,
}

impl<'a> Cursor<'a> {
    fn u32le(&mut self) -> Option<u32> {
        let b = self.data.get(self.off..self.off + 4)?;
        self.off += 4;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }
    fn u64le(&mut self) -> Option<u64> {
        let b = self.data.get(self.off..self.off + 8)?;
        self.off += 8;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }
    fn string(&mut self) -> Option<String> {
        let len = self.u64le()? as usize;
        if len > 65_536 {
            return None;
        }
        let slice = self.data.get(self.off..self.off + len)?;
        self.off += len;
        Some(one_line(&String::from_utf8_lossy(slice)))
    }
    fn skip_value(&mut self, ty: u32, depth: i32, steps: &mut i32) -> bool {
        if depth > 4 || *steps <= 0 {
            return false;
        }
        *steps -= 1;
        let avail = self.data.len().saturating_sub(self.off);
        match ty {
            0 | 1 | 7 => self.skip(1),
            2 | 3 => self.skip(2),
            4 | 5 | 6 => self.skip(4),
            8 => self.skip_string(),
            10 | 11 | 12 => self.skip(8),
            9 => {
                let (Some(elem), Some(count)) = (self.u32le(), self.u64le()) else { return false };
                if count > 500_000 {
                    return false;
                }
                let each = match elem {
                    0 | 1 | 7 => 1usize,
                    2 | 3 => 2,
                    4 | 5 | 6 => 4,
                    10 | 11 | 12 => 8,
                    _ => 0,
                };
                if each > 0 {
                    return count.checked_mul(each as u64).map(|n| (n as usize) <= avail).unwrap_or(false) && self.skip((count as usize) * each);
                }
                for _ in 0..count {
                    if !self.skip_value(elem, depth + 1, steps) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }
    fn skip(&mut self, n: usize) -> bool {
        if self.off + n <= self.data.len() {
            self.off += n;
            true
        } else {
            false
        }
    }
    fn skip_string(&mut self) -> bool {
        let Some(len) = self.u64le() else { return false };
        if len > 65_536 {
            return false;
        }
        self.skip(len as usize)
    }
}

fn read_gguf(path: &Path) -> Option<MlSummary> {
    let data = read_prefix(path, 8 * 1024 * 1024)?;
    parse_gguf_header(&data)
}

pub fn parse_gguf_header(data: &[u8]) -> Option<MlSummary> {
    if data.len() < 24 || &data[0..4] != b"GGUF" {
        return None;
    }
    let mut cur = Cursor { data, off: 4 };
    let version = cur.u32le()?;
    if !(2..=3).contains(&version) {
        return None;
    }
    let tensor_count = cur.u64le()?;
    if tensor_count > 100_000 {
        return None;
    }
    let kv_count = cur.u64le()?;
    if kv_count > 4_096 {
        return None;
    }
    let mut model_name: Option<String> = None;
    let mut architecture: Option<String> = None;
    let mut file_type_code: Option<u32> = None;
    let mut kv_complete = true;
    let mut steps: i32 = 500_000;
    for _ in 0..kv_count {
        let (Some(key), Some(val_type)) = (cur.string(), cur.u32le()) else {
            kv_complete = false;
            break;
        };
        if val_type == 8 && (key == "general.name" || key == "general.architecture") {
            let Some(val) = cur.string() else {
                kv_complete = false;
                break;
            };
            if key == "general.name" {
                model_name = cleaned(Some(val));
            } else {
                architecture = cleaned(Some(val));
            }
        } else if val_type == 4 && key == "general.file_type" {
            let Some(ft) = cur.u32le() else {
                kv_complete = false;
                break;
            };
            file_type_code = Some(ft);
        } else if !cur.skip_value(val_type, 0, &mut steps) {
            kv_complete = false;
            break;
        }
    }
    let mut tensors: Vec<MlTensor> = Vec::new();
    let mut total_params: i64 = 0;
    let mut type_counts: HashMap<String, i64> = HashMap::new();
    if kv_complete {
        for _ in 0..tensor_count.min(2_000) {
            let (Some(name), Some(n_dims)) = (cur.string(), cur.u32le()) else { break };
            if n_dims > 8 {
                break;
            }
            let mut shape: Vec<i64> = Vec::new();
            let mut ok = true;
            for _ in 0..n_dims {
                match cur.u64le() {
                    Some(d) if d <= i64::MAX as u64 => shape.push(d as i64),
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
            let (Some(ggml_type), Some(_offset)) = (cur.u32le(), cur.u64le()) else { break };
            let dtype = ggml_type_name(ggml_type);
            let params = parameter_count(&shape);
            total_params = total_params.saturating_add(params);
            *type_counts.entry(dtype.clone()).or_default() += params.max(1);
            tensors.push(MlTensor { name, shape, dtype, parameters: params });
        }
    }
    let precision = file_type_code
        .and_then(gguf_file_type_name)
        .or_else(|| type_counts.iter().max_by_key(|(_, v)| *v).map(|(k, _)| k.clone()));
    if tensors.is_empty() && model_name.is_none() && architecture.is_none() && precision.is_none() {
        return None;
    }
    Some(MlSummary {
        format: "GGUF".into(),
        model_name,
        architecture,
        precision,
        total_parameters: (total_params > 0).then_some(total_params),
        shape_description: None,
        tensors,
        samples: Vec::new(),
    })
}

fn read_npy(path: &Path) -> Option<MlSummary> {
    let data = read_prefix(path, 64 * 1024)?;
    parse_npy_header(&data)
}

fn extract_quoted(text: &str, key: &str) -> Option<String> {
    let at = text.find(key)?;
    let rest = &text[at + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let quote = after.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let body = &after[quote.len_utf8()..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

fn extract_shape(text: &str) -> Vec<i64> {
    let Some(at) = text.find("'shape'").or_else(|| text.find("\"shape\"")) else { return Vec::new() };
    let Some(open_rel) = text[at..].find('(') else { return Vec::new() };
    let open = at + open_rel;
    let Some(close_rel) = text[open..].find(')') else { return Vec::new() };
    let inside = &text[open + 1..open + close_rel];
    inside.split(',').filter_map(|t| t.trim().parse::<i64>().ok()).collect()
}

fn npy_samples(payload: &[u8], descr: &str, max_count: usize) -> Vec<String> {
    if descr.starts_with('>') || max_count == 0 {
        return Vec::new();
    }
    let core = descr.trim_matches(|c| matches!(c, '<' | '|' | '='));
    let mut out = Vec::new();
    let mut off = 0usize;
    let take = |payload: &[u8], off: &mut usize, n: usize| -> Option<Vec<u8>> {
        let chunk = payload.get(*off..*off + n)?.to_vec();
        *off += n;
        Some(chunk)
    };
    for _ in 0..max_count {
        match core {
            "f4" => match take(payload, &mut off, 4) {
                Some(b) => out.push(format_float(f32::from_le_bytes(b.try_into().unwrap()) as f64, 6)),
                None => break,
            },
            "f8" => match take(payload, &mut off, 8) {
                Some(b) => out.push(format_float(f64::from_le_bytes(b.try_into().unwrap()), 8)),
                None => break,
            },
            "i4" => match take(payload, &mut off, 4) {
                Some(b) => out.push(i32::from_le_bytes(b.try_into().unwrap()).to_string()),
                None => break,
            },
            "i8" => match take(payload, &mut off, 8) {
                Some(b) => out.push(i64::from_le_bytes(b.try_into().unwrap()).to_string()),
                None => break,
            },
            "u1" => match take(payload, &mut off, 1) {
                Some(b) => out.push(b[0].to_string()),
                None => break,
            },
            _ => break,
        }
    }
    out
}

fn format_float(v: f64, sig: usize) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let s = format!("{:.*e}", sig.saturating_sub(1), v);
    // Trim to significant digits like upstream's .significantDigits.
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

pub fn parse_npy_header(data: &[u8]) -> Option<MlSummary> {
    if data.len() < 10 || &data[0..6] != b"\x93NUMPY" {
        return None;
    }
    let (header_len, header_off) = match data[6] {
        1 => {
            let len = u16::from_le_bytes([data[8], data[9]]) as usize;
            (len, 10usize)
        }
        2 | 3 => {
            if data.len() < 12 {
                return None;
            }
            let len = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
            (len, 12usize)
        }
        _ => return None,
    };
    if header_len == 0 || header_len > 32_768 || header_off + header_len > data.len() {
        return None;
    }
    let header_text = String::from_utf8_lossy(&data[header_off..header_off + header_len]).into_owned();
    let descr = extract_quoted(&header_text, "'descr'").or_else(|| extract_quoted(&header_text, "\"descr\""))?;
    let shape = extract_shape(&header_text);
    let dtype = numpy_dtype_name(&descr);
    let params = parameter_count(&shape);
    let shape_text = if shape.is_empty() {
        "scalar".to_string()
    } else {
        shape.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" × ")
    };
    let samples = npy_samples(&data[header_off + header_len..], &descr, (params.max(0) as usize).min(200));
    Some(MlSummary {
        format: "NumPy".into(),
        model_name: None,
        architecture: None,
        precision: Some(dtype.clone()),
        total_parameters: (params > 0).then_some(params),
        shape_description: Some(shape_text),
        tensors: vec![MlTensor { name: "array".into(), shape, dtype, parameters: params }],
        samples,
    })
}

/// Format a parameter count like upstream (1.2B / 3.4M / 5.6K).
pub fn format_parameters(count: i64) -> String {
    if count >= 1_000_000_000 {
        format!("{:.2}B", count as f64 / 1e9)
    } else if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1e6)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1e3)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safetensors_header_parses_tensors_and_metadata() {
        let json = br#"{"__metadata__":{"modelspec.title":"Tiny Net","architecture":"llama"},"w":{"dtype":"F16","shape":[2,3],"data_offsets":[0,24]},"b":{"dtype":"F32","shape":[3],"data_offsets":[24,36]}}"#;
        let s = parse_safetensors_header(json).unwrap();
        assert_eq!(s.format, "SafeTensors");
        assert_eq!(s.model_name.as_deref(), Some("Tiny Net"));
        assert_eq!(s.architecture.as_deref(), Some("llama"));
        assert_eq!(s.tensors.len(), 2);
        // Sorted keys: "b" (3 params, FP32) before "w" (6 params, FP16).
        assert_eq!(s.tensors[0].name, "b");
        assert_eq!(s.tensors[1].parameters, 6);
        assert_eq!(s.total_parameters, Some(9));
        // Dominant precision by parameter weight: F16 (6) over F32 (3).
        assert_eq!(s.precision.as_deref(), Some("FP16"));
        assert_eq!(format_parameters(1_234_567_890), "1.23B");
    }

    #[test]
    fn npy_header_parses_shape_dtype_and_samples() {
        let mut data = Vec::new();
        data.extend_from_slice(b"\x93NUMPY\x01\x00");
        let header = "{'descr': '<f4', 'fortran_order': False, 'shape': (2, 3), }";
        let pad = (64 - (10 + header.len() + 1) % 64) % 64;
        let header_padded = format!("{}{}", header, " ".repeat(pad));
        let header_padded = format!("{}\n", header_padded);
        data.extend_from_slice(&(header_padded.len() as u16).to_le_bytes());
        data.extend_from_slice(header_padded.as_bytes());
        for v in [1.5f32, -2.25, 3.0, 4.0, 5.0, 6.0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let s = parse_npy_header(&data).unwrap();
        assert_eq!(s.format, "NumPy");
        assert_eq!(s.precision.as_deref(), Some("float32"));
        assert_eq!(s.shape_description.as_deref(), Some("2 × 3"));
        assert_eq!(s.total_parameters, Some(6));
        assert_eq!(s.samples.len(), 6);
        assert!(s.samples[0].starts_with("1.5"), "{:?}", s.samples);
    }

    #[test]
    fn gguf_header_parses_metadata_and_tensors() {
        let mut data = Vec::new();
        data.extend_from_slice(b"GGUF");
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&1u64.to_le_bytes()); // tensor count
        data.extend_from_slice(&2u64.to_le_bytes()); // kv count
        let put_str = |data: &mut Vec<u8>, s: &str| {
            data.extend_from_slice(&(s.len() as u64).to_le_bytes());
            data.extend_from_slice(s.as_bytes());
        };
        put_str(&mut data, "general.name");
        data.extend_from_slice(&8u32.to_le_bytes()); // string type
        put_str(&mut data, "TinyGGUF");
        put_str(&mut data, "general.file_type");
        data.extend_from_slice(&4u32.to_le_bytes()); // uint32 type
        data.extend_from_slice(&15u32.to_le_bytes()); // Q4_K_M
        // tensor info
        put_str(&mut data, "blk.0.weight");
        data.extend_from_slice(&2u32.to_le_bytes()); // n_dims
        data.extend_from_slice(&4u64.to_le_bytes());
        data.extend_from_slice(&8u64.to_le_bytes());
        data.extend_from_slice(&12u32.to_le_bytes()); // Q4_K
        data.extend_from_slice(&0u64.to_le_bytes()); // offset
        let s = parse_gguf_header(&data).unwrap();
        assert_eq!(s.format, "GGUF");
        assert_eq!(s.model_name.as_deref(), Some("TinyGGUF"));
        assert_eq!(s.precision.as_deref(), Some("Q4_K_M"));
        assert_eq!(s.tensors.len(), 1);
        assert_eq!(s.tensors[0].parameters, 32);
        assert_eq!(s.tensors[0].dtype, "Q4_K");
    }

    #[test]
    fn junk_is_refused() {
        assert!(parse_safetensors_header(b"not json").is_none());
        assert!(parse_gguf_header(b"NOPE12345678901234567890").is_none());
        assert!(parse_npy_header(b"junk").is_none());
    }
}
