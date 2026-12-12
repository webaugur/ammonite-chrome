//! Single-file .theme packs: a ZIP archive (manifest.json + theme.json + optional assets/*).
//! Plain JSON presets are still accepted on load.
use crate::model::ThemeConfig;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub const FORMAT: &str = "ammonite-chrome-theme";
pub const SCHEMA_VERSION: u32 = 1;

const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub format: String,
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub assets: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ThemePack {
    pub theme: ThemeConfig,
    /// Bundled extra entries (assets/* and anything else that isn't manifest/theme.json), kept so
    /// re-exporting does not drop them.
    pub assets: Vec<(String, Vec<u8>)>,
    /// True if the file was a legacy plain-JSON preset rather than a ZIP pack.
    pub legacy_json: bool,
}

impl ThemePack {
    pub fn from_config(theme: ThemeConfig) -> Self {
        Self { theme, assets: vec![], legacy_json: false }
    }
    pub fn asset_count(&self) -> usize {
        self.assets.iter().filter(|(n, _)| n.starts_with("assets/")).count()
    }
}

/// Reject absolute paths, drive letters, backslashes and any ".." component.
pub fn safe_zip_path(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') || name.contains('\\') || name.contains('\0') {
        return false;
    }
    let b = name.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return false;
    }
    !name.split('/').any(|c| c == "..")
}

fn now_iso() -> String {
    gtk::glib::DateTime::now_local()
        .and_then(|d| d.format("%Y-%m-%dT%H:%M:%S%:z"))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn load(path: &Path) -> Result<ThemePack, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{}: file is too large", path.display()));
    }
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    load_bytes(&data).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn load_bytes(data: &[u8]) -> Result<ThemePack, String> {
    if data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06") {
        return load_zip(data);
    }
    let text = std::str::from_utf8(data).map_err(|_| "not a .theme ZIP pack or JSON preset".to_string())?;
    if text.trim_start_matches('\u{feff}').trim_start().starts_with('{') {
        let theme = ThemeConfig::from_json(text)?;
        return Ok(ThemePack { theme, assets: vec![], legacy_json: true });
    }
    Err("not a .theme ZIP pack or JSON preset".into())
}

fn read_limited<R: Read>(r: R, limit: u64, what: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    r.take(limit + 1).read_to_end(&mut buf).map_err(|e| format!("{what}: {e}"))?;
    if buf.len() as u64 > limit {
        return Err(format!("{what}: entry is too large"));
    }
    Ok(buf)
}

fn load_zip(data: &[u8]) -> Result<ThemePack, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| format!("bad ZIP: {e}"))?;
    if z.len() > MAX_ENTRIES {
        return Err("too many entries in pack".into());
    }
    let mut theme_json: Option<String> = None;
    let mut manifest: Option<Manifest> = None;
    let mut assets = vec![];
    let mut total = 0u64;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|e| format!("bad ZIP entry: {e}"))?;
        let name = f.name().map_err(|e| format!("bad ZIP entry name: {e}"))?.to_string();
        if !safe_zip_path(&name) {
            return Err(format!("unsafe path in pack: {name:?}"));
        }
        if let Some(m) = f.enclosed_name() {
            if m != std::path::Path::new(&name) && name.trim_end_matches('/') != m.to_string_lossy() {
                return Err(format!("unsafe path in pack: {name:?}"));
            }
        } else {
            return Err(format!("unsafe path in pack: {name:?}"));
        }
        if f.is_dir() {
            continue;
        }
        if f.size() > MAX_ENTRY_BYTES {
            return Err(format!("{name}: entry is too large"));
        }
        let bytes = read_limited(f, MAX_ENTRY_BYTES, &name)?;
        total += bytes.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err("pack contents are too large".into());
        }
        match name.as_str() {
            "theme.json" => {
                theme_json = Some(String::from_utf8(bytes).map_err(|_| "theme.json is not UTF-8".to_string())?)
            }
            "manifest.json" => {
                let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| format!("manifest.json: {e}"))?;
                manifest = Some(m);
            }
            _ => assets.push((name, bytes)),
        }
    }
    if let Some(m) = &manifest {
        if m.format != FORMAT {
            return Err(format!("not an ammonite-chrome theme pack (format {:?})", m.format));
        }
        if m.schema_version > SCHEMA_VERSION {
            return Err(format!("pack schema_version {} is newer than this version supports ({SCHEMA_VERSION})", m.schema_version));
        }
    }
    let theme_json = theme_json.ok_or_else(|| "pack has no theme.json".to_string())?;
    let theme = ThemeConfig::from_json(&theme_json).map_err(|e| format!("theme.json: {e}"))?;
    Ok(ThemePack { theme, assets, legacy_json: false })
}

pub fn to_zip_bytes(pack: &ThemePack) -> Result<Vec<u8>, String> {
    let mut names: Vec<String> = pack.assets.iter().map(|(n, _)| n.clone()).collect();
    names.sort();
    let manifest = Manifest {
        format: FORMAT.into(),
        schema_version: SCHEMA_VERSION,
        name: pack.theme.name.clone(),
        description: pack.theme.description.clone(),
        created_at: now_iso(),
        assets: names,
    };
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, data: &[u8]| -> Result<(), String> {
        w.start_file(name, opts).map_err(|e| e.to_string())?;
        w.write_all(data).map_err(|e| e.to_string())
    };
    put("manifest.json", serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?.as_bytes())?;
    put("theme.json", pack.theme.to_json().as_bytes())?;
    for (n, d) in &pack.assets {
        if !safe_zip_path(n) || n == "manifest.json" || n == "theme.json" {
            return Err(format!("unsafe asset path {n:?}"));
        }
        put(n, d)?;
    }
    let cur = w.finish().map_err(|e| e.to_string())?;
    Ok(cur.into_inner())
}

pub fn save(path: &Path, pack: &ThemePack) -> Result<(), String> {
    let bytes = to_zip_bytes(pack)?;
    let tmp = path.with_extension("theme.tmp");
    let mut f = File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(&bytes).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn theme_file_name(name: &str) -> String {
    crate::apply::preset_file_name(name).trim_end_matches(".json").to_string() + ".theme"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;

    fn full_config() -> ThemeConfig {
        let mut c = presets::find("GNOME 2 Classic (Clearlooks)").unwrap();
        c.colors.insert("accent_bg_color".into(), "rgba(1,2,3,0.50)".into());
        c.geometry.sidebar_width = Some(240);
        c.gnome.font_name = Some("Ubuntu Sans 13".into());
        c.gnome.monospace_font_name = Some("Ubuntu Sans Mono 12".into());
        c.gnome.cursor_theme = Some("Yaru".into());
        c.gnome.button_layout = Some(":minimize,maximize,close".into());
        c.gnome.enable_animations = Some(false);
        c.gnome.text_scaling_factor = Some(1.25);
        c.ammonite.insert("spatial-mode".into(), serde_json::Value::Bool(true));
        c.ammonite.insert("click-policy".into(), serde_json::Value::String("double".into()));
        c.custom_css = "label { font-weight: bold; }".into();
        c.legacy.gtk_theme = Some("Yaru-dark".into());
        c.legacy.sync_gtk3 = true;
        c.legacy.gtk3_extra_css = "menubar { padding: 0; }".into();
        c.apply_gnome = false;
        c
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ammonite-chrome-pack-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn zip_round_trip_keeps_every_section_and_assets() {
        let d = tmp("rt");
        let mut p = ThemePack::from_config(full_config());
        p.assets.push(("assets/wallpapers/bg.png".into(), vec![1, 2, 3, 4]));
        p.assets.push(("assets/sounds/beam.oga".into(), b"OggS".to_vec()));
        let path = d.join("full.theme");
        save(&path, &p).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.starts_with(b"PK\x03\x04"));
        let mut z = zip::ZipArchive::new(Cursor::new(raw.clone())).unwrap();
        let names: Vec<String> = z.file_names().map(|s| s.unwrap().to_string()).collect();
        assert!(names.contains(&"manifest.json".to_string()) && names.contains(&"theme.json".to_string()));
        let m: Manifest = serde_json::from_reader(z.by_name("manifest.json").unwrap()).unwrap();
        assert_eq!(m.format, FORMAT);
        assert_eq!(m.schema_version, 1);
        assert_eq!(m.name, p.theme.name);
        assert_eq!(m.assets, vec!["assets/sounds/beam.oga", "assets/wallpapers/bg.png"]);
        let back = load(&path).unwrap();
        assert_eq!(back.theme, p.theme);
        assert_eq!(back.assets, p.assets);
        assert_eq!(back.asset_count(), 2);
        assert!(!back.legacy_json);
        // re-export keeps assets
        let again = to_zip_bytes(&back).unwrap();
        assert_eq!(load_bytes(&again).unwrap().assets, p.assets);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (n, d) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(d).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn rejects_unsafe_paths() {
        let t = full_config().to_json();
        for bad in ["../evil", "assets/../../evil", "/etc/passwd", "assets\\x"] {
            let z = zip_with(&[("theme.json", t.as_bytes()), (bad, b"x")]);
            let e = load_bytes(&z).unwrap_err();
            assert!(e.contains("unsafe"), "{bad}: {e}");
        }
        assert!(safe_zip_path("assets/a..b/c"));
        assert!(!safe_zip_path(".."));
    }

    #[test]
    fn loads_legacy_plain_json_and_rejects_garbage() {
        let c = full_config();
        let p = load_bytes(c.to_json().as_bytes()).unwrap();
        assert!(p.legacy_json);
        assert_eq!(p.theme, c);
        assert!(load_bytes(b"hello").is_err());
        let z = zip_with(&[("manifest.json", br#"{"format":"other","schema_version":1,"name":"x"}"#), ("theme.json", c.to_json().as_bytes())]);
        assert!(load_bytes(&z).unwrap_err().contains("not an ammonite-chrome"));
    }

    #[test]
    fn theme_file_names() {
        assert_eq!(theme_file_name("Yaru Dark (Orange)"), "Yaru-Dark--Orange.theme");
    }
}

