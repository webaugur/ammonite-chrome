//! Wallpaper page: dynamic Theme Group -> Clans (with roles) chooser
//! (wallpaper light/dark, icon theme, GNOME accent color, GTK palette, Ptyxis palette),
//! a thumbnail grid of installed and bundled wallpapers, and "Add/Load custom wallpaper...".
//! Changes apply immediately and are not part of the theme Apply flow.
//! Clicking a wallpaper does not rebuild the list, so nothing scrolls or moves by itself.
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Toast = Rc<dyn Fn(&str)>;
type Assets = Rc<dyn Fn() -> Vec<(String, Vec<u8>)>>;

/// Legacy Cherokee tuple list kept for backward-compatible fallback when no
/// group.json is found on disk: (id, English name, icon theme directory suffix).
pub const CLANS: &[(&str, &str, &str)] = &[
    ("wolf", "Wolf", "Wolf"),
    ("paint", "Paint", "Paint"),
    ("deer", "Deer", "Deer"),
    ("bird", "Bird", "Bird"),
    ("longhair", "Long Hair", "LongHair"),
    ("blue", "Blue", "Blue"),
    ("wildpotato", "Wild Potato", "WildPotato"),
];

const VALID_GNOME_ACCENTS: &[&str] = &[
    "blue", "teal", "green", "yellow", "orange", "red", "pink", "purple", "slate",
];

const EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg"];
const CLAN_BEGIN: &str = "/* BEGIN ammonite-clan */";
const CLAN_END: &str = "/* END ammonite-clan */";
const CSS: &str = ".wp-thumb { padding: 3px; border-radius: 8px; border: 3px solid transparent; background: none; }
.wp-current { border-color: @accent_bg_color; }
.wp-thumb picture { border-radius: 5px; }
.clan-card { padding: 8px 10px; }
.clan-role { font-size: 0.85em; opacity: 0.78; }";

#[derive(Debug, Clone, Deserialize)]
pub struct AccentColor {
    pub gnome: String,
    #[serde(default)]
    pub hex: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClanDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon_suffix: String,
    #[serde(default)]
    pub icon_theme: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub short: String,
    #[serde(default)]
    pub accent_color: Option<AccentColor>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub wallpaper_light: String,
    #[serde(default)]
    pub wallpaper_dark: String,
    #[serde(default)]
    pub gtk_light: String,
    #[serde(default)]
    pub gtk_dark: String,
    #[serde(default)]
    pub ptyxis_palette: String,
}

impl ClanDef {
    pub fn short_role(&self) -> &str {
        if !self.short.is_empty() {
            &self.short
        } else {
            &self.role
        }
    }

    pub fn swatch_hex(&self) -> Option<&str> {
        self.color
            .as_deref()
            .or_else(|| self.accent_color.as_ref().and_then(|a| a.hex.as_deref()))
            .filter(|h| h.starts_with('#') && (h.len() == 4 || h.len() == 7))
    }

    pub fn resolved_icon_theme(&self, group: &ThemeGroup) -> String {
        if !self.icon_theme.is_empty() {
            self.icon_theme.clone()
        } else {
            format!("{}-{}", group.base_icon_theme, self.icon_suffix)
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThemeGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub default_clan: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub base_icon_theme: String,
    pub clans: Vec<ClanDef>,
    #[serde(skip)]
    pub root_dir: PathBuf,
}

fn home_data() -> PathBuf {
    glib::user_data_dir()
}
fn user_bg_dir() -> PathBuf {
    home_data().join("backgrounds")
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn scan(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if depth > 0 {
                scan(&p, depth - 1, out);
            }
        } else if is_image(&p) {
            out.push(p);
        }
    }
}

fn load_group_from_dir(dir: &Path) -> Option<ThemeGroup> {
    let candidates = [dir.join("palette/group.json"), dir.join("group.json")];
    let manifest = candidates.into_iter().find(|p| p.is_file())?;
    let raw = std::fs::read_to_string(&manifest).ok()?;
    let mut grp: ThemeGroup = serde_json::from_str(&raw).ok()?;
    if grp.clans.is_empty() {
        return None;
    }
    grp.root_dir = dir.to_path_buf();
    if grp.title.is_empty() {
        grp.title = format!("Ammonite {} Clans", grp.name);
    }
    Some(grp)
}

fn fallback_cherokee_group() -> ThemeGroup {
    let root = [
        PathBuf::from("/usr/share/ammonite-chrome/clans"),
        glib::home_dir().join("Documents/Grok_Automation/ammonite-live/assets/cherokee-themes"),
    ]
    .into_iter()
    .find(|p| p.is_dir())
    .unwrap_or_else(|| PathBuf::from("/usr/share/ammonite-chrome/clans"));

    let accents = [
        ("wolf", "red", "#B22A2A", "Protectors · War Chiefs"),
        ("paint", "slate", "#5F5A53", "Medicine people · Healers"),
        ("deer", "orange", "#7B4F2C", "Runners · Hunters · Messengers"),
        ("bird", "purple", "#6A3E9E", "Spiritual messengers · Keepers of birds"),
        ("longhair", "yellow", "#C49A2B", "Teachers · Peace Chiefs"),
        ("blue", "blue", "#2A55A0", "Children's medicine · Healers"),
        ("wildpotato", "green", "#3E7F3A", "Keepers of the land · Gatherers"),
    ];
    let clans = CLANS
        .iter()
        .map(|(id, name, suffix)| {
            let (gnome, hex, short) = accents
                .iter()
                .find(|a| a.0 == *id)
                .map(|a| (a.1, a.2, a.3))
                .unwrap_or(("blue", "#3584e4", ""));
            ClanDef {
                id: (*id).into(),
                name: (*name).into(),
                icon_suffix: (*suffix).into(),
                icon_theme: format!("Ammonite-Cherokee-{suffix}"),
                role: short.into(),
                short: short.into(),
                accent_color: Some(AccentColor {
                    gnome: gnome.into(),
                    hex: Some(hex.into()),
                }),
                color: Some(hex.into()),
                description: None,
                wallpaper_light: format!("wallpapers/{id}-light.jpg"),
                wallpaper_dark: format!("wallpapers/{id}-dark.jpg"),
                gtk_light: format!("palette/gtk/{id}-light.css"),
                gtk_dark: format!("palette/gtk/{id}-dark.css"),
                ptyxis_palette: format!("palette/ptyxis/Cherokee-{id}.palette"),
            }
        })
        .collect();

    ThemeGroup {
        id: "cherokee".into(),
        name: "Cherokee".into(),
        title: "Ammonite Cherokee Seven Clans".into(),
        default_clan: Some("wildpotato".into()),
        description: "The seven traditional Cherokee clans.".into(),
        base_icon_theme: "Ammonite-Cherokee".into(),
        clans,
        root_dir: root,
    }
}

/// Discover all installed Theme Groups from system and user directories.
pub fn discover_theme_groups() -> Vec<ThemeGroup> {
    let mut bases = vec![
        PathBuf::from("/usr/share/ammonite-chrome/clans"),
        home_data().join("ammonite-chrome/clans"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dev_clans) = exe
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .map(|p| p.join("data/clans"))
        {
            if dev_clans.is_dir() {
                bases.push(dev_clans);
            }
        }
    }

    let mut groups: Vec<ThemeGroup> = vec![];
    let mut seen: HashSet<String> = HashSet::new();

    for base in bases {
        if !base.is_dir() {
            continue;
        }
        // Check group manifest directly at base (legacy Cherokee root layout).
        if let Some(g) = load_group_from_dir(&base) {
            if seen.insert(g.id.clone()) {
                groups.push(g);
            }
        }
        // Scan immediate subdirectories for modular Theme Groups (e.g. clans/unix/).
        if let Ok(rd) = std::fs::read_dir(&base) {
            let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            for sub in dirs {
                if let Some(g) = load_group_from_dir(&sub) {
                    if seen.insert(g.id.clone()) {
                        groups.push(g);
                    }
                }
            }
        }
    }

    if !seen.contains("cherokee") {
        groups.push(fallback_cherokee_group());
    }

    groups.sort_by(|a, b| {
        let rank = |id: &str| match id {
            "cherokee" => 0u8,
            "unix" => 1u8,
            _ => 2u8,
        };
        rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.name.cmp(&b.name))
    });
    groups
}

fn resolve_group_file(group: &ThemeGroup, rel: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    if !rel.is_empty() {
        let p = group.root_dir.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    extra.iter().find(|p| p.is_file()).cloned()
}

fn clan_wallpaper(group: &ThemeGroup, clan: &ClanDef, dark: bool) -> Option<PathBuf> {
    let rel = if dark { &clan.wallpaper_dark } else { &clan.wallpaper_light };
    let fallback_name = format!("{}-{}.jpg", clan.id, if dark { "dark" } else { "light" });
    let extra = [
        PathBuf::from(format!("/usr/share/backgrounds/ammonite-{}/{fallback_name}", group.id)),
        PathBuf::from("/usr/share/ammonite-chrome/clans").join(rel),
    ];
    resolve_group_file(group, rel, &extra)
}

fn uri(p: &Path) -> String {
    gio::File::for_path(p).uri().to_string()
}

fn path_of_uri(u: &str) -> Option<PathBuf> {
    gio::File::for_uri(u).path()
}

fn bg() -> gio::Settings {
    gio::Settings::new("org.gnome.desktop.background")
}

fn set_background(light: &Path, dark: &Path) -> Result<(), String> {
    let s = bg();
    s.set_string("picture-uri", &uri(light)).map_err(|e| e.to_string())?;
    s.set_string("picture-uri-dark", &uri(dark)).map_err(|e| e.to_string())?;
    gio::Settings::sync();
    Ok(())
}

fn current_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let s = bg();
    (path_of_uri(&s.string("picture-uri")), path_of_uri(&s.string("picture-uri-dark")))
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)?.flatten() {
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if s.is_dir() {
            copy_dir(&s, &d)?;
        } else {
            std::fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

fn is_valid_gnome_accent(name: &str) -> bool {
    VALID_GNOME_ACCENTS.contains(&name)
}

fn set_gnome_accent(gnome_accent: &str) -> bool {
    if !is_valid_gnome_accent(gnome_accent) {
        return false;
    }
    let Some(schema) = gio::SettingsSchemaSource::default().and_then(|s| s.lookup("org.gnome.desktop.interface", true)) else {
        return false;
    };
    if !schema.has_key("accent-color") {
        return false;
    }
    gio::Settings::new("org.gnome.desktop.interface")
        .set_string("accent-color", gnome_accent)
        .is_ok()
}

fn clan_block_bounds(s: &str) -> Option<(usize, usize)> {
    let a = s.find(CLAN_BEGIN)?;
    let e = s[a..].find(CLAN_END)? + a + CLAN_END.len();
    let e = if s[e..].starts_with('\n') { e + 1 } else { e };
    Some((a, e))
}

/// ":root { --name: value; }" mirror of every "@define-color name value;" in a clan palette.
/// Libadwaita 1.9 paints with the CSS variables, and an earlier ammonite-chrome block sets
/// them in ":root", so @define-color alone never reaches GTK4/Libadwaita windows.
fn root_vars_from_defines(css: &str, indent: &str) -> String {
    let mut out = format!("{indent}:root {{\n");
    for line in css.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("@define-color") else { continue };
        let Some(rest) = rest.strip_suffix(';') else { continue };
        let mut it = rest.split_whitespace();
        let (Some(name), Some(_)) = (it.next(), it.next()) else { continue };
        let value = rest.trim_start()[name.len()..].trim();
        if name.is_empty() || value.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        out += &format!("{indent}  --{}: {value};\n", name.replace('_', "-"));
    }
    out += &format!("{indent}}}\n");
    out
}

/// Dynamic clan block body: the light palette (named colors + :root variables), then the
/// dark palette inside "@media (prefers-color-scheme: dark)". GTK 4.22 re-evaluates that
/// media query live when GNOME color-scheme changes, so running apps switch too.
pub fn dynamic_clan_css(light: &str, dark: &str) -> String {
    let light = light.trim_end();
    let dark = dark.trim_end();
    let mut s = String::new();
    s += "/* Light palette (also the fallback when the desktop is in light mode) */\n";
    s += light;
    s += "\n";
    s += &root_vars_from_defines(light, "");
    s += "\n/* Dark palette: follows GNOME Settings > Appearance (color-scheme prefer-dark) */\n";
    s += "@media (prefers-color-scheme: dark) {\n";
    for line in dark.lines() {
        if line.trim().is_empty() {
            s += "\n";
        } else {
            s += &format!("  {line}\n");
        }
    }
    s += &root_vars_from_defines(dark, "  ");
    s += "}\n";
    s
}

/// Remove the clan block (wherever it is) from s, returning (rest, removed_block).
fn take_clan_block(s: &str) -> (String, Option<String>) {
    match clan_block_bounds(s) {
        Some((a, e)) => (format!("{}{}", &s[..a], &s[e..]), Some(s[a..e].to_string())),
        None => (s.to_string(), None),
    }
}

/// gtk-3.0/gtk.css text without any ammonite-chrome or ammonite-clan marker blocks.
pub fn strip_gtk3_blocks(s: &str) -> String {
    let mut out = s.to_string();
    loop {
        let next = crate::css::remove_block(&out);
        let (next, _) = take_clan_block(&next);
        if next == out {
            return out;
        }
        out = next;
    }
}

/// Strip static managed blocks from ~/.config/gtk-3.0/gtk.css. Returns true if changed.
fn clear_gtk3_static_blocks() -> std::io::Result<bool> {
    let target = glib::user_config_dir().join("gtk-3.0").join("gtk.css");
    let Ok(existing) = std::fs::read_to_string(&target) else { return Ok(false) };
    let out = strip_gtk3_blocks(&existing);
    if out == existing {
        return Ok(false);
    }
    std::fs::write(&target, out)?;
    Ok(true)
}

/// Put the clan GTK palette in its own marked block at the END of gtk.css, after the
/// ammonite-chrome managed block. Later rules win for :root variables, so a clan block
/// placed before the ammonite-chrome block would be overridden by it.
fn write_clan_css(css: &str) -> std::io::Result<()> {
    let dir = glib::user_config_dir().join("gtk-4.0");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join("gtk.css");
    let existing = std::fs::read_to_string(&target).unwrap_or_default();
    std::fs::write(&target, place_clan_block(&existing, css))
}

/// gtk.css text with the clan block (re)written at the end; everything else untouched.
pub fn place_clan_block(existing: &str, css: &str) -> String {
    let (mut rest, _) = take_clan_block(existing);
    if !rest.is_empty() && !rest.ends_with('\n') {
        rest.push('\n');
    }
    let body = css.trim_end();
    format!("{rest}{CLAN_BEGIN}\n{body}\n{CLAN_END}\n")
}

/// After ammonite-chrome writes/replaces its own block (a first Apply appends it at the
/// end), move an existing clan block back to the end so the clan keeps winning.
pub fn keep_clan_block_last(target: &std::path::Path) -> std::io::Result<()> {
    let Ok(existing) = std::fs::read_to_string(target) else { return Ok(()) };
    let (rest, Some(block)) = take_clan_block(&existing) else { return Ok(()) };
    if existing.ends_with(&block) {
        return Ok(());
    }
    let mut out = rest;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out += &block;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    std::fs::write(target, out)
}

fn parse_ptyxis_palette_name(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Name=") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn ptyxis_palette_name(group: &ThemeGroup, clan: &ClanDef, palette_path: Option<&Path>) -> String {
    if let Some(p) = palette_path {
        if let Ok(text) = std::fs::read_to_string(p) {
            if let Some(name) = parse_ptyxis_palette_name(&text) {
                return name;
            }
        }
    }
    if group.id == "cherokee" {
        format!("Cherokee {} Clan", clan.name)
    } else {
        format!("{} {}", group.name, clan.name)
    }
}

fn set_ptyxis_palette(name: &str) -> bool {
    let Some(schema) = gio::SettingsSchemaSource::default().and_then(|s| s.lookup("org.gnome.Ptyxis.Profile", true)) else {
        return false;
    };
    let app = gio::Settings::new("org.gnome.Ptyxis");
    let mut uuids: Vec<String> = app.strv("profile-uuids").iter().map(|s| s.to_string()).collect();
    let def = app.string("default-profile-uuid").to_string();
    if !def.is_empty() && !uuids.contains(&def) {
        uuids.push(def);
    }
    let mut ok = false;
    for u in uuids {
        let path = format!("/org/gnome/Ptyxis/Profiles/{u}/");
        let ps = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, Some(&path));
        ok |= ps.set_string("palette", name).is_ok();
    }
    ok
}

fn current_ptyxis_palette() -> Option<String> {
    let schema = gio::SettingsSchemaSource::default()?.lookup("org.gnome.Ptyxis.Profile", true)?;
    let def = gio::Settings::new("org.gnome.Ptyxis").string("default-profile-uuid").to_string();
    if def.is_empty() {
        return None;
    }
    let path = format!("/org/gnome/Ptyxis/Profiles/{def}/");
    Some(gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, Some(&path)).string("palette").to_string())
}

/// Active (group_id, clan_id): from Ptyxis palette if it matches a clan, else from wallpaper paths.
pub fn current_clan(groups: &[ThemeGroup]) -> Option<(String, String)> {
    if let Some(p) = current_ptyxis_palette() {
        for g in groups {
            for c in &g.clans {
                let pal_src = resolve_group_file(g, &c.ptyxis_palette, &[]);
                if p == ptyxis_palette_name(g, c, pal_src.as_deref()) {
                    return Some((g.id.clone(), c.id.clone()));
                }
            }
        }
    }
    let (l, d) = current_paths();
    for cur in [d, l].into_iter().flatten() {
        for g in groups {
            for c in &g.clans {
                if let Some(wl) = clan_wallpaper(g, c, false) {
                    if same(&cur, &wl) {
                        return Some((g.id.clone(), c.id.clone()));
                    }
                }
                if let Some(wd) = clan_wallpaper(g, c, true) {
                    if same(&cur, &wd) {
                        return Some((g.id.clone(), c.id.clone()));
                    }
                }
            }
        }
    }
    None
}

/// Apply a clan from a Theme Group. Returns a short summary of what was set.
pub fn apply_clan_def(group: &ThemeGroup, clan: &ClanDef) -> Result<String, String> {
    let mut done: Vec<String> = vec![];
    let mut skipped: Vec<String> = vec![];

    match (clan_wallpaper(group, clan, false), clan_wallpaper(group, clan, true)) {
        (Some(l), Some(d)) => {
            set_background(&l, &d)?;
            done.push("wallpaper".into());
        }
        _ => return Err(format!("Wallpapers for {} · {} were not found", group.name, clan.name)),
    }

    // Icon theme: use installed copy if present, otherwise copy from the Theme Group directory.
    let icon = clan.resolved_icon_theme(group);
    let sys = PathBuf::from("/usr/share/icons").join(&icon);
    let usr = home_data().join("icons").join(&icon);
    let have_icon = if sys.join("index.theme").is_file() || usr.join("index.theme").is_file() {
        true
    } else if let Some(src) = resolve_group_file(group, &format!("icons/{icon}/index.theme"), &[]) {
        let base_ok = if !group.base_icon_theme.is_empty() {
            let base_sys = PathBuf::from("/usr/share/icons").join(&group.base_icon_theme).join("index.theme");
            let base_usr = home_data().join("icons").join(&group.base_icon_theme);
            if base_sys.is_file() || base_usr.join("index.theme").is_file() {
                true
            } else if let Some(bsrc) = resolve_group_file(group, &format!("icons/{}/index.theme", group.base_icon_theme), &[]) {
                copy_dir(bsrc.parent().unwrap(), &base_usr).is_ok()
            } else {
                true
            }
        } else {
            true
        };
        copy_dir(src.parent().unwrap(), &usr).is_ok() && base_ok
    } else {
        false
    };
    if have_icon {
        gio::Settings::new("org.gnome.desktop.interface")
            .set_string("icon-theme", &icon)
            .map_err(|e| e.to_string())?;
        done.push("icons".into());
    } else {
        skipped.push("icons".into());
    }

    // GNOME accent color
    if let Some(ac) = &clan.accent_color {
        if set_gnome_accent(&ac.gnome) {
            done.push("accent".into());
        }
    }

    // GTK palette (libadwaita named colors + :root variables): write BOTH light and dark,
    // dark inside @media (prefers-color-scheme: dark), so toggling GNOME light/dark switches
    // GTK4/Libadwaita apps live, like the wallpaper does.
    let resolve_variant = |rel: &str, variant: &str| {
        let extra = [PathBuf::from(format!(
            "/usr/share/ammonite-{}/palette/gtk/{}-{variant}.css",
            group.id, clan.id
        ))];
        resolve_group_file(group, rel, &extra).and_then(|p| std::fs::read_to_string(&p).ok())
    };
    match (resolve_variant(&clan.gtk_light, "light"), resolve_variant(&clan.gtk_dark, "dark")) {
        (None, None) => skipped.push("GTK palette".into()),
        (l, d) => {
            // If one variant is missing, use the other for both (still static, but valid).
            let light = l.clone().or_else(|| d.clone()).unwrap_or_default();
            let dark = d.or(l).unwrap_or_default();
            match write_clan_css(&dynamic_clan_css(&light, &dark)) {
                Ok(()) => done.push("GTK palette (light + dark)".into()),
                Err(e) => return Err(format!("Could not write GTK palette: {e}")),
            }
        }
    }

    // Legacy GTK3 apps: remove static ammonite-chrome / ammonite-clan marker blocks from
    // ~/.config/gtk-3.0/gtk.css so GTK3 follows org.gnome.desktop.interface gtk-theme
    // (Adwaita <-> Adwaita-dark), which ammonite-top-menubar keeps in sync with Light/Dark.
    // User CSS outside the markers is preserved.
    if clear_gtk3_static_blocks().unwrap_or(false) {
        done.push("GTK3 static theme blocks cleared".into());
    }

    // Ptyxis palette: install .palette file into user's palette folder and select by Name=.
    let pal_dir = home_data().join("org.gnome.Ptyxis/palettes");
    let pal_file_name = Path::new(&clan.ptyxis_palette)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}-{}.palette", group.name, clan.id));
    let pal_extra = [PathBuf::from(format!(
        "/etc/skel/.local/share/org.gnome.Ptyxis/palettes/{pal_file_name}"
    ))];
    let pal_src = resolve_group_file(group, &clan.ptyxis_palette, &pal_extra);
    let pal_dst = pal_dir.join(&pal_file_name);
    let pal_ok = if pal_dst.is_file() {
        true
    } else if let Some(src) = &pal_src {
        std::fs::create_dir_all(&pal_dir)
            .and_then(|_| std::fs::copy(src, &pal_dst))
            .is_ok()
    } else {
        false
    };
    let pal_name = ptyxis_palette_name(group, clan, if pal_dst.is_file() { Some(pal_dst.as_path()) } else { pal_src.as_deref() });
    if pal_ok && set_ptyxis_palette(&pal_name) {
        done.push("Ptyxis palette".into());
    } else {
        skipped.push("Ptyxis palette".into());
    }
    gio::Settings::sync();

    let mut msg = format!("{} · {} applied: {}", group.name, clan.name, done.join(", "));
    if !skipped.is_empty() {
        msg.push_str(&format!(" (not available: {})", skipped.join(", ")));
    }
    Ok(msg)
}

enum Src {
    File(PathBuf),
    Bundled(String, Vec<u8>),
}

struct Item {
    src: Src,
    #[allow(dead_code)]
    label: String,
    button: gtk::Button,
}

struct Page {
    toast: Toast,
    assets: Assets,
    groups: Vec<ThemeGroup>,
    active_group_idx: RefCell<usize>,
    selected_clan_id: RefCell<String>,
    group_desc: gtk::Label,
    clan_flow: gtk::FlowBox,
    clan_status: gtk::Label,
    flow: gtk::FlowBox,
    items: RefCell<Vec<Item>>,
}

impl Page {
    fn active_group(&self) -> &ThemeGroup {
        let idx = *self.active_group_idx.borrow();
        &self.groups[idx.min(self.groups.len().saturating_sub(1))]
    }

    fn rebuild_clans(self: &Rc<Self>) {
        while let Some(c) = self.clan_flow.first_child() {
            self.clan_flow.remove(&c);
        }
        let g = self.active_group();
        self.group_desc.set_text(&g.description);

        let cur_sel = self.selected_clan_id.borrow().clone();
        let target_id = if g.clans.iter().any(|c| c.id == cur_sel) {
            cur_sel
        } else {
            g.default_clan
                .clone()
                .filter(|d| g.clans.iter().any(|c| &c.id == d))
                .or_else(|| g.clans.first().map(|c| c.id.clone()))
                .unwrap_or_default()
        };
        *self.selected_clan_id.borrow_mut() = target_id.clone();

        let mut leader: Option<gtk::ToggleButton> = None;
        for c in &g.clans {
            let tb = gtk::ToggleButton::new();
            tb.add_css_class("clan-card");
            if let Some(l) = &leader {
                tb.set_group(Some(l));
            } else {
                leader = Some(tb.clone());
            }

            let vbox = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let title_lbl = gtk::Label::new(None);
            title_lbl.set_xalign(0.0);
            let esc_name = glib::markup_escape_text(&c.name);
            if let Some(hex) = c.swatch_hex() {
                title_lbl.set_markup(&format!(
                    "<span foreground=\"{hex}\">●</span> <b>{esc_name}</b>"
                ));
            } else {
                title_lbl.set_markup(&format!("<b>{esc_name}</b>"));
            }
            vbox.append(&title_lbl);

            let role_text = c.short_role();
            if !role_text.is_empty() {
                let role_lbl = gtk::Label::new(Some(role_text));
                role_lbl.set_xalign(0.0);
                role_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
                role_lbl.add_css_class("clan-role");
                vbox.append(&role_lbl);
            }
            tb.set_child(Some(&vbox));

            let mut tip = if !c.role.is_empty() {
                format!("{} — {}", c.name, c.role)
            } else {
                c.name.clone()
            };
            if let Some(desc) = &c.description {
                if !desc.is_empty() {
                    tip.push('\n');
                    tip.push_str(desc);
                }
            }
            tb.set_tooltip_text(Some(&tip));
            tb.set_active(c.id == target_id);

            let st = self.clone();
            let cid = c.id.clone();
            tb.connect_toggled(move |b| {
                if b.is_active() {
                    *st.selected_clan_id.borrow_mut() = cid.clone();
                    st.update_clan_status();
                }
            });
            self.clan_flow.insert(&tb, -1);
        }
        self.update_clan_status();
    }

    fn update_clan_status(&self) {
        let g = self.active_group();
        let sel = self.selected_clan_id.borrow().clone();
        let active = current_clan(&self.groups);
        let active_txt = active.and_then(|(gid, cid)| {
            let ag = self.groups.iter().find(|x| x.id == gid)?;
            let ac = ag.clans.iter().find(|x| x.id == cid)?;
            Some(format!("{} · {}", ag.name, ac.name))
        });
        let sel_txt = g
            .clans
            .iter()
            .find(|c| c.id == sel)
            .map(|c| {
                if !c.short_role().is_empty() {
                    format!("{} · {} — {}", g.name, c.name, c.short_role())
                } else {
                    format!("{} · {}", g.name, c.name)
                }
            })
            .unwrap_or_default();

        match active_txt {
            Some(a) => self.clan_status.set_text(&format!("Active: {a}   |   Selected: {sel_txt}")),
            None => self.clan_status.set_text(&format!("Selected: {sel_txt}")),
        }
    }

    fn refresh_marks(&self) {
        let (l, d) = current_paths();
        for it in self.items.borrow().iter() {
            let on = match &it.src {
                Src::File(p) => l.as_deref().is_some_and(|c| same(c, p)) || d.as_deref().is_some_and(|c| same(c, p)),
                Src::Bundled(name, _) => {
                    let dst = user_bg_dir().join(Path::new(name).file_name().unwrap_or_default());
                    l.as_deref().is_some_and(|c| same(c, &dst)) || d.as_deref().is_some_and(|c| same(c, &dst))
                }
            };
            if on {
                it.button.add_css_class("wp-current");
            } else {
                it.button.remove_css_class("wp-current");
            }
        }
        self.update_clan_status();
    }

    fn add_item(self: &Rc<Self>, src: Src, label: String, thumb: &Path) {
        let pic = gtk::Picture::for_filename(thumb);
        pic.set_content_fit(gtk::ContentFit::Cover);
        pic.set_size_request(160, 100);
        let btn = gtk::Button::builder().child(&pic).tooltip_text(&label).build();
        btn.add_css_class("wp-thumb");
        let idx = self.items.borrow().len();
        let st = self.clone();
        btn.connect_clicked(move |_| {
            let items = st.items.borrow();
            let Some(it) = items.get(idx) else { return };
            let target = match &it.src {
                Src::File(p) => Ok(p.clone()),
                Src::Bundled(name, data) => {
                    let dir = user_bg_dir();
                    let dst = dir.join(Path::new(name).file_name().unwrap_or_default());
                    std::fs::create_dir_all(&dir)
                        .and_then(|_| std::fs::write(&dst, data))
                        .map(|_| dst)
                        .map_err(|e| format!("Could not save wallpaper: {e}"))
                }
            };
            match target.and_then(|p| set_background(&p, &p).map(|_| p)) {
                Ok(p) => (st.toast)(&format!("Wallpaper: {}", it_label(&p))),
                Err(e) => (st.toast)(&e),
            }
            drop(items);
            st.refresh_marks();
        });
        self.flow.insert(&btn, -1);
        self.items.borrow_mut().push(Item { src, label, button: btn });
    }

    fn populate(self: &Rc<Self>) {
        while let Some(c) = self.flow.first_child() {
            self.flow.remove(&c);
        }
        self.items.borrow_mut().clear();

        let mut files: Vec<PathBuf> = vec![];
        scan(&user_bg_dir(), 2, &mut files);
        for g in &self.groups {
            scan(&g.root_dir.join("wallpapers"), 1, &mut files);
        }
        scan(Path::new("/usr/share/backgrounds"), 3, &mut files);

        let mut seen: Vec<PathBuf> = vec![];
        for p in files {
            if seen.iter().any(|s| same(s, &p)) {
                continue;
            }
            seen.push(p.clone());
            let label = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            self.add_item(Src::File(p.clone()), label, &p);
        }
        for (name, data) in (self.assets)() {
            if !name.starts_with("assets/wallpapers/") || !is_image(Path::new(&name)) {
                continue;
            }
            let label = format!(
                "{} (theme)",
                Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            );
            let tmp = glib::user_cache_dir()
                .join("ammonite-chrome/theme-wallpapers")
                .join(Path::new(&name).file_name().unwrap_or_default());
            let _ = std::fs::create_dir_all(tmp.parent().unwrap()).and_then(|_| std::fs::write(&tmp, &data));
            self.add_item(Src::Bundled(name, data), label, &tmp);
        }
        self.refresh_marks();
    }
}

fn it_label(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn group_box(title: &str, desc: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(title).description(desc).build()
}

pub fn page(
    toast: impl Fn(&str) + 'static,
    assets: impl Fn() -> Vec<(String, Vec<u8>)> + 'static,
    window: impl Fn() -> Option<adw::ApplicationWindow> + 'static,
) -> gtk::Widget {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    let page = adw::PreferencesPage::new();
    let groups = discover_theme_groups();

    // Pick initial group & clan from current desktop state (defaulting to Cherokee / Wild Potato).
    let (init_g_idx, init_c_id) = match current_clan(&groups) {
        Some((gid, cid)) => {
            let idx = groups.iter().position(|g| g.id == gid).unwrap_or(0);
            (idx, cid)
        }
        None => {
            let cid = groups
                .first()
                .and_then(|g| g.default_clan.clone().or_else(|| g.clans.first().map(|c| c.id.clone())))
                .unwrap_or_else(|| "wildpotato".into());
            (0, cid)
        }
    };

    // --- Theme Groups & Clans ---
    let cg = group_box(
        "Theme Groups & Clans",
        "Choose a top-level Theme Group and one of its Clans, then press Apply Clan to set light/dark wallpapers, icon theme, GNOME accent color, GTK palette, and Ptyxis terminal palette.",
    );
    let cbox = gtk::Box::new(gtk::Orientation::Vertical, 10);

    // Top-level Theme Group switcher row
    let group_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    group_bar.add_css_class("linked");
    let mut group_buttons: Vec<(usize, gtk::ToggleButton)> = vec![];
    let mut g_leader: Option<gtk::ToggleButton> = None;
    for (idx, g) in groups.iter().enumerate() {
        let tb = gtk::ToggleButton::with_label(&format!("{} ({})", g.name, g.clans.len()));
        if let Some(l) = &g_leader {
            tb.set_group(Some(l));
        } else {
            g_leader = Some(tb.clone());
        }
        tb.set_active(idx == init_g_idx);
        tb.set_tooltip_text(Some(&g.title));
        group_bar.append(&tb);
        group_buttons.push((idx, tb));
    }
    cbox.append(&group_bar);

    let group_desc = gtk::Label::new(None);
    group_desc.set_xalign(0.0);
    group_desc.set_wrap(true);
    group_desc.add_css_class("dim-label");
    cbox.append(&group_desc);

    let clan_flow = gtk::FlowBox::new();
    clan_flow.set_selection_mode(gtk::SelectionMode::None);
    clan_flow.set_max_children_per_line(4);
    clan_flow.set_min_children_per_line(2);
    clan_flow.set_column_spacing(6);
    clan_flow.set_row_spacing(6);
    clan_flow.set_homogeneous(true);
    cbox.append(&clan_flow);

    let clan_status = gtk::Label::new(None);
    clan_status.set_xalign(0.0);
    clan_status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    clan_status.set_hexpand(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&clan_status);
    let apply = gtk::Button::with_label("Apply Clan");
    apply.add_css_class("suggested-action");
    row.append(&apply);
    cbox.append(&row);
    cg.add(&cbox);
    page.add(&cg);

    // --- Wallpapers ---
    let wg = group_box("Wallpapers", "Click a wallpaper to use it for both light and dark style. The current one is outlined.");
    let wflow = gtk::FlowBox::new();
    wflow.set_selection_mode(gtk::SelectionMode::None);
    wflow.set_max_children_per_line(4);
    wflow.set_min_children_per_line(2);
    wflow.set_column_spacing(6);
    wflow.set_row_spacing(6);
    wflow.set_homogeneous(true);
    let add = gtk::Button::with_label("Add/Load custom wallpaper...");
    add.set_halign(gtk::Align::Start);
    wg.set_header_suffix(Some(&add));
    wg.add(&wflow);
    page.add(&wg);

    let st = Rc::new(Page {
        toast: Rc::new(toast),
        assets: Rc::new(assets),
        groups,
        active_group_idx: RefCell::new(init_g_idx),
        selected_clan_id: RefCell::new(init_c_id),
        group_desc,
        clan_flow,
        clan_status,
        flow: wflow,
        items: RefCell::new(vec![]),
    });

    for (idx, tb) in group_buttons {
        let st = st.clone();
        tb.connect_toggled(move |b| {
            if b.is_active() {
                *st.active_group_idx.borrow_mut() = idx;
                st.rebuild_clans();
            }
        });
    }

    st.rebuild_clans();
    st.populate();

    {
        let st = st.clone();
        apply.connect_clicked(move |_| {
            let g = st.active_group();
            let sel = st.selected_clan_id.borrow().clone();
            let Some(c) = g.clans.iter().find(|x| x.id == sel) else { return };
            match apply_clan_def(g, c) {
                Ok(m) => (st.toast)(&m),
                Err(e) => (st.toast)(&e),
            }
            st.refresh_marks();
        });
    }

    {
        let st = st.clone();
        add.connect_clicked(move |_| {
            let st = st.clone();
            let win = window();
            glib::spawn_future_local(async move {
                let filter = gtk::FileFilter::new();
                filter.set_name(Some("Images"));
                for e in EXTS {
                    filter.add_pattern(&format!("*.{e}"));
                    filter.add_pattern(&format!("*.{}", e.to_uppercase()));
                }
                let filters = gio::ListStore::new::<gtk::FileFilter>();
                filters.append(&filter);
                let d = gtk::FileDialog::builder().title("Add/Load custom wallpaper").filters(&filters).build();
                let file = match d.open_future(win.as_ref()).await {
                    Ok(f) => f,
                    Err(e) => {
                        if !e.matches(gtk::DialogError::Dismissed) {
                            (st.toast)(&format!("Could not open the file chooser: {e}"));
                        }
                        return;
                    }
                };
                let Some(src) = file.path() else {
                    (st.toast)("That file is not on this computer");
                    return;
                };
                let dir = user_bg_dir();
                let dst = dir.join(src.file_name().unwrap_or_default());
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    (st.toast)(&format!("Could not copy wallpaper: {e}"));
                    return;
                }
                if !same(&src, &dst) {
                    if let Err(e) = std::fs::copy(&src, &dst) {
                        (st.toast)(&format!("Could not copy wallpaper: {e}"));
                        return;
                    }
                }
                match set_background(&dst, &dst) {
                    Ok(()) => (st.toast)(&format!("Wallpaper: {}", it_label(&dst))),
                    Err(e) => (st.toast)(&format!("Could not set wallpaper: {e}")),
                }
                st.populate();
            });
        });
    }

    // Keep marks current if the background changes elsewhere.
    {
        let st = st.clone();
        bg().connect_changed(Some("picture-uri"), move |_, _| st.refresh_marks());
    }
    page.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ptyxis_palette_name() {
        assert_eq!(
            parse_ptyxis_palette_name("[Palette]\nName=UNIX AT&T\n[Light]\n"),
            Some("UNIX AT&T".to_string())
        );
        assert_eq!(
            parse_ptyxis_palette_name("[Palette]\nName=Cherokee Wild Potato Clan\n"),
            Some("Cherokee Wild Potato Clan".to_string())
        );
    }

    #[test]
    fn validates_gnome_accents() {
        assert!(is_valid_gnome_accent("green"));
        assert!(is_valid_gnome_accent("slate"));
        assert!(!is_valid_gnome_accent("neon"));
    }

    #[test]
    fn loads_cherokee_manifest_from_repo() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/clans");
        let grp = load_group_from_dir(&dir).expect("cherokee group.json should parse");
        assert_eq!(grp.id, "cherokee");
        assert_eq!(grp.clans.len(), 7);
        assert_eq!(grp.default_clan.as_deref(), Some("wildpotato"));
    }

    #[test]
    fn dynamic_clan_css_has_light_then_dark_media_with_root_vars() {
        let light = "/* L */\n@define-color window_bg_color #F7F5EA;\n@define-color accent_color #2E8B8B;\n";
        let dark = "/* D */\n@define-color window_bg_color #12191A;\n@define-color accent_color #5AC4C4;\n";
        let css = dynamic_clan_css(light, dark);
        let m = css.find("@media (prefers-color-scheme: dark)").expect("dark media query");
        let (l, d) = css.split_at(m);
        assert!(l.contains("@define-color window_bg_color #F7F5EA;"));
        assert!(l.contains("--window-bg-color: #F7F5EA;"));
        assert!(l.contains("--accent-color: #2E8B8B;"));
        assert!(!l.contains("#12191A"));
        assert!(d.contains("  @define-color window_bg_color #12191A;"));
        assert!(d.contains("--window-bg-color: #12191A;"));
        assert!(d.contains("--accent-color: #5AC4C4;"));
        assert!(css.trim_end().ends_with('}'));
    }

    #[test]
    fn clan_block_goes_last_and_replaces_old_top_block() {
        let chrome = "/* BEGIN ammonite-chrome */\n:root { --window-bg-color: #242424; }\n/* END ammonite-chrome */\n";
        let old = format!("/* BEGIN ammonite-clan */\nold light only\n/* END ammonite-clan */\n{chrome}/* my css */\n");
        let out = place_clan_block(&old, "new dynamic");
        assert_eq!(out.matches("BEGIN ammonite-clan").count(), 1);
        assert!(!out.contains("old light only"));
        assert!(out.find("END ammonite-chrome").unwrap() < out.find("BEGIN ammonite-clan").unwrap());
        assert!(out.contains("/* my css */"));
        assert!(out.ends_with("/* END ammonite-clan */\n"));
        // idempotent
        assert_eq!(place_clan_block(&out, "new dynamic"), out);
    }
    #[test]
    fn gtk3_strip_removes_managed_blocks_and_keeps_user_css() {
        let s = "/* user top */\n/* BEGIN ammonite-chrome */\n@import url(\"yaru-dark.css\");\n/* END ammonite-chrome */\n/* BEGIN ammonite-clan */\n@define-color x #000;\n/* END ammonite-clan */\n/* user bottom */\n";
        let out = strip_gtk3_blocks(s);
        assert_eq!(out, "/* user top */\n/* user bottom */\n");
        assert_eq!(strip_gtk3_blocks(&out), out);
        assert_eq!(strip_gtk3_blocks("/* only user */\n"), "/* only user */\n");
    }
}
