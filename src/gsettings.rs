use crate::model::ThemeConfig;
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const IFACE: &str = "org.gnome.desktop.interface";
pub const WM: &str = "org.gnome.desktop.wm.preferences";
pub const AMMONITE: &str = "com.webaugur.ammonite.preferences";
pub const MUTTER: &str = "org.gnome.mutter";

pub fn settings_for(schema: &str) -> Option<(gio::Settings, gio::SettingsSchema)> {
    let src = gio::SettingsSchemaSource::default()?;
    let sc = src.lookup(schema, true)?;
    Some((gio::Settings::new(schema), sc))
}

/// Keys shown on the Mutter tab, in display order (output-luminance is raw
/// a(ssssud) calibration data and is shown read-only, never stored in a theme).
pub const MUTTER_KEYS: &[&str] = &[
    "attach-modal-dialogs",
    "center-new-windows",
    "auto-maximize",
    "edge-tiling",
    "draggable-border-width",
    "focus-change-on-pointer-rest",
    "dynamic-workspaces",
    "workspaces-only-on-primary",
    "experimental-features",
    "check-alive-timeout",
    "overlay-key",
    "locate-pointer-key",
];

/// Read the live org.gnome.mutter values into cfg.mutter (read-only).
pub fn read_mutter(cfg: &mut ThemeConfig) {
    let Some((s, sc)) = settings_for(MUTTER) else { return };
    for key in MUTTER_KEYS {
        if !sc.has_key(key) {
            continue;
        }
        let v = s.value(key);
        let t = v.type_().as_str().to_string();
        let j = match t.as_str() {
            "b" => v.get::<bool>().map(serde_json::Value::Bool),
            "i" => v.get::<i32>().map(|x| serde_json::Value::from(x)),
            "u" => v.get::<u32>().map(|x| serde_json::Value::from(x)),
            "s" => v.get::<String>().map(serde_json::Value::String),
            "as" => v.get::<Vec<String>>().map(|xs| {
                serde_json::Value::Array(xs.into_iter().map(serde_json::Value::String).collect())
            }),
            _ => None,
        };
        if let Some(j) = j {
            cfg.mutter.insert(key.to_string(), j);
        }
    }
}

fn json_to_variant(v: &serde_json::Value, ty: &str) -> Option<glib::Variant> {
    use glib::prelude::ToVariant;
    Some(match (v, ty) {
        (serde_json::Value::Bool(b), "b") => b.to_variant(),
        (serde_json::Value::Number(n), "i") => i32::try_from(n.as_i64()?).ok()?.to_variant(),
        (serde_json::Value::Number(n), "u") => u32::try_from(n.as_u64()?).ok()?.to_variant(),
        (serde_json::Value::String(x), "s") => x.to_variant(),
        (serde_json::Value::Array(a), "as") => a
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect::<Option<Vec<String>>>()?
            .to_variant(),
        _ => return None,
    })
}

/// Write cfg.mutter to org.gnome.mutter (only called from Apply, with apply_gnome on).
pub fn apply_mutter(cfg: &ThemeConfig, rep: &mut ApplyReport) {
    let Some((s, sc)) = settings_for(MUTTER) else { return };
    for (k, v) in &cfg.mutter {
        if !MUTTER_KEYS.contains(&k.as_str()) || !sc.has_key(k) {
            continue;
        }
        let ty = sc.key(k).value_type().as_str().to_string();
        match json_to_variant(v, &ty) {
            Some(var) => set_checked(&s, &sc, k, var, rep),
            None => rep.errors.push(format!("{k}: wrong type in theme")),
        }
    }
}

/// Flag nicks of org.gnome.mutter experimental-features from the installed schema.
pub fn mutter_experimental_flags() -> Vec<String> {
    let Some((_, sc)) = settings_for(MUTTER) else { return vec![] };
    if !sc.has_key("experimental-features") {
        return vec![];
    }
    let r = sc.key("experimental-features").range();
    let kind = r.child_value(0).get::<String>().unwrap_or_default();
    if kind != "flags" && kind != "enum" {
        return vec![];
    }
    r.child_value(1).as_variant().and_then(|v| v.get::<Vec<String>>()).unwrap_or_default()
}

pub fn mutter_available() -> bool {
    settings_for(MUTTER).is_some()
}

pub fn mutter_has_key(key: &str) -> bool {
    settings_for(MUTTER).map(|(_, sc)| sc.has_key(key)).unwrap_or(false)
}

/// Read the live GNOME / Ammonite values into cfg (read-only).
pub fn read_current(cfg: &mut ThemeConfig) {
    if let Some((s, sc)) = settings_for(IFACE) {
        let gs = |k: &str| if sc.has_key(k) { Some(s.string(k).to_string()) } else { None };
        let g = &mut cfg.gnome;
        g.color_scheme = gs("color-scheme");
        g.accent_color = gs("accent-color");
        g.icon_theme = gs("icon-theme");
        g.cursor_theme = gs("cursor-theme");
        g.font_name = gs("font-name");
        g.document_font_name = gs("document-font-name");
        g.monospace_font_name = gs("monospace-font-name");
        g.font_hinting = gs("font-hinting");
        g.font_antialiasing = gs("font-antialiasing");
        g.text_scaling_factor =
            sc.has_key("text-scaling-factor").then(|| s.double("text-scaling-factor"));
        g.enable_animations = sc.has_key("enable-animations").then(|| s.boolean("enable-animations"));
        cfg.legacy.gtk_theme = gs("gtk-theme");
    }
    if let Some((s, sc)) = settings_for(WM) {
        if sc.has_key("button-layout") {
            cfg.gnome.button_layout = Some(s.string("button-layout").to_string());
        }
    }
    if let Some((s, _)) = settings_for(AMMONITE) {
        for k in ammonite_keys() {
            let v = match k.kind {
                AKind::Bool => serde_json::Value::Bool(s.boolean(&k.key)),
                AKind::Enum(_) => serde_json::Value::String(s.string(&k.key).to_string()),
            };
            cfg.ammonite.insert(k.key.clone(), v);
        }
    }
    read_mutter(cfg);
}

#[derive(Default, Debug)]
pub struct ApplyReport {
    pub changed: Vec<String>,
    pub errors: Vec<String>,
}

fn set_checked(s: &gio::Settings, sc: &gio::SettingsSchema, key: &str, v: glib::Variant, rep: &mut ApplyReport) {
    if !sc.has_key(key) {
        return;
    }
    let k = sc.key(key);
    if k.value_type().as_str() != v.type_().as_str() {
        rep.errors.push(format!("{key}: wrong type"));
        return;
    }
    if !k.range_check(&v) {
        rep.errors.push(format!("{key}: {} is not allowed", v.print(false)));
        return;
    }
    if s.value(key) == v {
        return;
    }
    match s.set_value(key, &v) {
        Ok(()) => rep.changed.push(key.to_string()),
        Err(_) => rep.errors.push(format!("{key}: not writable")),
    }
}

/// Write GNOME 50 + legacy gtk-theme + Ammonite settings. Only called from Apply.
pub fn apply(cfg: &ThemeConfig) -> ApplyReport {
    use glib::prelude::ToVariant;
    let mut rep = ApplyReport::default();
    if let Some((s, sc)) = settings_for(IFACE) {
        let g = &cfg.gnome;
        let strings: [(&str, &Option<String>); 9] = [
            ("color-scheme", &g.color_scheme),
            ("accent-color", &g.accent_color),
            ("icon-theme", &g.icon_theme),
            ("cursor-theme", &g.cursor_theme),
            ("font-name", &g.font_name),
            ("document-font-name", &g.document_font_name),
            ("monospace-font-name", &g.monospace_font_name),
            ("font-hinting", &g.font_hinting),
            ("font-antialiasing", &g.font_antialiasing),
        ];
        for (k, v) in strings {
            if let Some(v) = v {
                set_checked(&s, &sc, k, v.to_variant(), &mut rep);
            }
        }
        if let Some(v) = g.text_scaling_factor {
            set_checked(&s, &sc, "text-scaling-factor", v.to_variant(), &mut rep);
        }
        if let Some(v) = g.enable_animations {
            set_checked(&s, &sc, "enable-animations", v.to_variant(), &mut rep);
        }
        if let Some(v) = &cfg.legacy.gtk_theme {
            set_checked(&s, &sc, "gtk-theme", v.to_variant(), &mut rep);
        }
    }
    if let (Some((s, sc)), Some(v)) = (settings_for(WM), &cfg.gnome.button_layout) {
        set_checked(&s, &sc, "button-layout", v.to_variant(), &mut rep);
    }
    if let Some((s, sc)) = settings_for(AMMONITE) {
        for (k, v) in &cfg.ammonite {
            let var = match v {
                serde_json::Value::Bool(b) => b.to_variant(),
                serde_json::Value::String(x) => x.to_variant(),
                _ => continue,
            };
            set_checked(&s, &sc, k, var, &mut rep);
        }
    }
    apply_mutter(cfg, &mut rep);
    gio::Settings::sync();
    rep
}

#[derive(Clone, Debug)]
pub enum AKind {
    Bool,
    Enum(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct AKey {
    pub key: String,
    pub summary: String,
    pub kind: AKind,
}

/// Boolean and enum keys of the installed Ammonite preferences schema (empty if not installed).
pub fn ammonite_keys() -> Vec<AKey> {
    let Some(src) = gio::SettingsSchemaSource::default() else { return vec![] };
    let Some(sc) = src.lookup(AMMONITE, true) else { return vec![] };
    let mut out = vec![];
    for name in sc.list_keys() {
        let k = sc.key(&name);
        let kind = if k.value_type().as_str() == "b" {
            AKind::Bool
        } else {
            let r = k.range();
            let is_enum = r.child_value(0).get::<String>().as_deref() == Some("enum");
            match (is_enum, r.child_value(1).as_variant().and_then(|v| v.get::<Vec<String>>())) {
                (true, Some(vals)) if !vals.is_empty() => AKind::Enum(vals),
                _ => continue,
            }
        };
        let summary = k.summary().map(|s| s.to_string()).unwrap_or_default();
        out.push(AKey { key: name.to_string(), summary, kind });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

fn search_dirs(sub: &str, home_legacy: &str) -> Vec<PathBuf> {
    let mut v = vec![glib::user_data_dir().join(sub), glib::home_dir().join(home_legacy)];
    for d in glib::system_data_dirs() {
        v.push(d.join(sub));
    }
    v
}

fn scan(dirs: Vec<PathBuf>, pred: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut set = BTreeSet::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && pred(&p) {
                set.insert(e.file_name().to_string_lossy().to_string());
            }
        }
    }
    set.into_iter().collect()
}

/// Legacy GTK3 themes (/usr/share/themes, ~/.local/share/themes, ~/.themes).
pub fn gtk_themes() -> Vec<String> {
    scan(search_dirs("themes", ".themes"), |p| p.join("gtk-3.0").is_dir() || p.join("gtk-4.0").is_dir())
}

pub fn icon_themes() -> Vec<String> {
    scan(search_dirs("icons", ".icons"), |p| {
        std::fs::read_to_string(p.join("index.theme")).map(|t| t.contains("Directories=")).unwrap_or(false)
    })
}

pub fn cursor_themes() -> Vec<String> {
    scan(search_dirs("icons", ".icons"), |p| p.join("cursors").is_dir())
}

