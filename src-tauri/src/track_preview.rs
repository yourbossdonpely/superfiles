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

//! Track previews for Super Files by Don PELY (IMP-052 slice).
//!
//! GPX tracks, KML LineStrings and GeoJSON LineStrings become ordered point
//! lists (lon/lat, optional elevation). Stats and drawing happen in the UI;
//! this module only extracts validated points (lon ±180, lat ±90), thinning
//! huge tracks by stride so previews stay fast.

use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const TRACK_BYTE_LIMIT: u64 = 32 * 1024 * 1024;
pub const TRACK_POINT_LIMIT: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPoint {
    pub lon: f64,
    pub lat: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ele: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPreview {
    pub format: String,
    pub name: String,
    pub points: Vec<TrackPoint>,
    pub truncated: bool,
}

fn valid_lon_lat(lon: f64, lat: f64) -> bool {
    lon.is_finite() && lat.is_finite() && lon >= -180.0 && lon <= 180.0 && lat >= -90.0 && lat <= 90.0
}

fn thin(points: Vec<TrackPoint>) -> (Vec<TrackPoint>, bool) {
    if points.len() <= TRACK_POINT_LIMIT {
        return (points, false);
    }
    let stride = points.len().div_ceil(TRACK_POINT_LIMIT).max(2);
    let mut out: Vec<TrackPoint> = points.into_iter().step_by(stride).collect();
    if out.len() > TRACK_POINT_LIMIT {
        out.truncate(TRACK_POINT_LIMIT);
    }
    (out, true)
}

fn track_kind(path: &Path) -> Result<&'static str, String> {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if name.ends_with(".gpx") {
        Ok("gpx")
    } else if name.ends_with(".kml") {
        Ok("kml")
    } else if name.ends_with(".geojson") || name.ends_with(".json") {
        Ok("geojson")
    } else {
        Err("This track format isn’t supported for preview.".to_string())
    }
}

fn xml_reader(xml: &[u8]) -> Result<Reader<&[u8]>, String> {
    if std::str::from_utf8(xml).is_err() {
        return Err("This track uses an encoding this preview can’t read.".to_string());
    }
    Ok(Reader::from_reader(xml))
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

fn parse_gpx(xml: &[u8]) -> Result<(String, Vec<TrackPoint>), String> {
    let mut reader = xml_reader(xml)?;
    let mut name = String::new();
    let mut in_name = false;
    let mut points = Vec::new();
    let mut cur: Option<(f64, f64)> = None;
    let mut ele: Option<f64> = None;
    let mut in_ele = false;
    loop {
        match reader.read_event().map_err(|_| "This track is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "name" => {
                    in_name = true;
                }
                "trkpt" => {
                    let lat: Option<f64> = attr_value(&e, "lat").and_then(|s| s.parse().ok());
                    let lon: Option<f64> = attr_value(&e, "lon").and_then(|s| s.parse().ok());
                    cur = match (lon, lat) {
                        (Some(lo), Some(la)) if valid_lon_lat(lo, la) => Some((lo, la)),
                        _ => None,
                    };
                    ele = None;
                }
                "ele" => in_ele = cur.is_some(),
                _ => {}
            },
            Event::Text(e) => {
                let t = e.xml_content(quick_xml::XmlVersion::Explicit1_0);
                if in_name && name.is_empty() {
                    // First <name> in the file (metadata or first track).
                    let s = t.trim().to_string();
                    if !s.is_empty() {
                        name = s.chars().take(200).collect();
                    }
                }
                if in_ele {
                    if let Ok(v) = t.trim().parse::<f64>() {
                        if v.is_finite() {
                            ele = Some(v);
                        }
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "name" => in_name = false,
                "ele" => in_ele = false,
                "trkpt" => {
                    if let Some((lon, lat)) = cur.take() {
                        points.push(TrackPoint { lon, lat, ele: ele.take() });
                    }
                }
                _ => {}
            },
            Event::Empty(e) => {
                if e.name().as_ref() == "trkpt" {
                    let lat: Option<f64> = attr_value(&e, "lat").and_then(|s| s.parse().ok());
                    let lon: Option<f64> = attr_value(&e, "lon").and_then(|s| s.parse().ok());
                    if let (Some(lo), Some(la)) = (lon, lat) {
                        if valid_lon_lat(lo, la) {
                            points.push(TrackPoint { lon: lo, lat: la, ele: None });
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((name, points))
}

fn parse_kml_coords(text: &str, points: &mut Vec<TrackPoint>) {
    for tup in text.split_whitespace() {
        let mut it = tup.split(',');
        let (lon, lat) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        let ele = it.next().unwrap_or("");
        if let (Ok(lo), Ok(la)) = (lon.parse::<f64>(), lat.parse::<f64>()) {
            if valid_lon_lat(lo, la) {
                let e = ele.parse::<f64>().ok().filter(|v| v.is_finite());
                points.push(TrackPoint { lon: lo, lat: la, ele: e });
            }
        }
    }
}

fn parse_kml(xml: &[u8]) -> Result<(String, Vec<TrackPoint>), String> {
    let mut reader = xml_reader(xml)?;
    let mut name = String::new();
    let mut in_name = false;
    let mut in_coords = false;
    let mut buf = String::new();
    let mut points = Vec::new();
    loop {
        match reader.read_event().map_err(|_| "This track is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "name" => in_name = name.is_empty(),
                "coordinates" => {
                    in_coords = true;
                    buf.clear();
                }
                _ => {}
            },
            Event::Text(e) => {
                let t = e.xml_content(quick_xml::XmlVersion::Explicit1_0);
                if in_name {
                    let s = t.trim().to_string();
                    if !s.is_empty() {
                        name = s.chars().take(200).collect();
                        in_name = false;
                    }
                }
                if in_coords {
                    buf.push_str(&t);
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "name" => in_name = false,
                "coordinates" => {
                    in_coords = false;
                    parse_kml_coords(&buf, &mut points);
                    buf.clear();
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((name, points))
}

fn parse_geojson(text: &str) -> Result<(String, Vec<TrackPoint>), String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "This GeoJSON file can’t be read.".to_string())?;
    let name = v
        .get("name")
        .and_then(|n| n.as_str())
        .map(|s| s.chars().take(200).collect::<String>())
        .unwrap_or_default();
    let mut points = Vec::new();
    let mut push_line = |coords: &serde_json::Value| {
        if let Some(line) = coords.as_array() {
            for pt in line {
                if let Some(pair) = pt.as_array() {
                    let lon = pair.first().and_then(|n| n.as_f64()).unwrap_or(f64::NAN);
                    let lat = pair.get(1).and_then(|n| n.as_f64()).unwrap_or(f64::NAN);
                    let ele = pair.get(2).and_then(|n| n.as_f64()).filter(|x| x.is_finite());
                    if valid_lon_lat(lon, lat) {
                        points.push(TrackPoint { lon, lat, ele });
                    }
                }
            }
        }
    };
    let geoms: Vec<&serde_json::Value> = match v.get("type").and_then(|t| t.as_str()) {
        Some("FeatureCollection") => v.get("features").and_then(|f| f.as_array()).map(|fs| fs.iter().filter_map(|f| f.get("geometry")).collect()).unwrap_or_default(),
        Some("Feature") => v.get("geometry").into_iter().collect(),
        _ => vec![&v],
    };
    for g in geoms {
        match g.get("type").and_then(|t| t.as_str()) {
            Some("LineString") => {
                if let Some(coords) = g.get("coordinates") {
                    push_line(coords);
                }
            }
            Some("MultiLineString") => {
                if let Some(lines) = g.get("coordinates").and_then(|c| c.as_array()) {
                    for line in lines {
                        push_line(line);
                    }
                }
            }
            _ => {}
        }
    }
    Ok((name, points))
}

pub fn preview_track(path: &Path) -> Result<TrackPreview, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut bytes = Vec::new();
    f.by_ref()
        .take(TRACK_BYTE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if bytes.len() as u64 > TRACK_BYTE_LIMIT {
        return Err("This track file is too large to preview.".to_string());
    }
    let kind = track_kind(path)?;
    let (format, (name, points)) = match kind {
        "gpx" => ("GPX", parse_gpx(&bytes)?),
        "kml" => ("KML", parse_kml(&bytes)?),
        _ => ("GeoJSON", parse_geojson(std::str::from_utf8(&bytes).map_err(|_| "This track uses an encoding this preview can’t read.".to_string())?)?),
    };
    if points.is_empty() {
        return Err("This track has no readable points.".to_string());
    }
    let (points, truncated) = thin(points);
    Ok(TrackPreview { format: format.into(), name, points, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn write_tmp(tag: &str, name: &str, bytes: &[u8]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("superfiles-track-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = root.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    const GPX: &str = r#"<?xml version="1.0"?><gpx version="1.1"><metadata><name>Morning Ride</name></metadata><trk><name>Loop</name><trkseg><trkpt lat="47.0" lon="8.0"><ele>400</ele></trkpt><trkpt lat="47.001" lon="8.001"><ele>410</ele></trkpt><trkpt lat="999" lon="8.0"/></trkseg></trk></gpx>"#;
    const KML: &str = r#"<?xml version="1.0"?><kml xmlns="http://x"><Document><name>Hike</name><Placemark><LineString><coordinates>8.0,47.0,400 8.001,47.001,410</coordinates></LineString></Placemark></Document></kml>"#;
    const GEO: &str = r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"x"},"geometry":{"type":"LineString","coordinates":[[8.0,47.0,400],[8.001,47.001]]}}]}"#;

    #[test]
    fn gpx_points_name_and_invalid_skipped() {
        let p = write_tmp("gpx", "a.gpx", GPX.as_bytes());
        let t = preview_track(&p).unwrap();
        assert_eq!(t.format, "GPX");
        assert_eq!(t.name, "Morning Ride");
        assert_eq!(t.points.len(), 2);
        assert_eq!((t.points[0].lon, t.points[0].lat, t.points[0].ele), (8.0, 47.0, Some(400.0)));
        assert!(!t.truncated);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn kml_and_geojson() {
        let p = write_tmp("kml", "a.kml", KML.as_bytes());
        let t = preview_track(&p).unwrap();
        assert_eq!((t.format.as_str(), t.name.as_str()), ("KML", "Hike"));
        assert_eq!(t.points.len(), 2);
        assert_eq!(t.points[1].ele, Some(410.0));
        let _ = fs::remove_dir_all(p.parent().unwrap());
        let q = write_tmp("geo", "a.geojson", GEO.as_bytes());
        let g = preview_track(&q).unwrap();
        assert_eq!(g.format, "GeoJSON");
        assert_eq!(g.points.len(), 2);
        assert_eq!(g.points[1].ele, None);
        let _ = fs::remove_dir_all(q.parent().unwrap());
    }

    #[test]
    fn thinning_and_empty() {
        let mut pts = String::new();
        for i in 0..60_000 {
            pts.push_str(&format!("<trkpt lat=\"47.0\" lon=\"8.{:05}\"/>", i % 10000));
        }
        let gpx = format!("<?xml version=\"1.0\"?><gpx><trk><trkseg>{}</trkseg></trk></gpx>", pts);
        let p = write_tmp("thin", "big.gpx", gpx.as_bytes());
        let t = preview_track(&p).unwrap();
        assert!(t.truncated);
        assert!(t.points.len() <= TRACK_POINT_LIMIT);
        assert_eq!(t.points[0].lon, 8.0);
        let _ = fs::remove_dir_all(p.parent().unwrap());
        let e = write_tmp("empty", "e.gpx", b"<?xml version=\"1.0\"?><gpx></gpx>");
        assert!(preview_track(&e).unwrap_err().contains("no readable points"));
        let _ = fs::remove_dir_all(e.parent().unwrap());
    }
}
