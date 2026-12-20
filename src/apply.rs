use crate::css;
use crate::gsettings;
use crate::model::ThemeConfig;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Paths {
    pub config: PathBuf,
}

impl Paths {
    /// Honors XDG_CONFIG_HOME (via GLib).
    pub fn from_env() -> Self {
        Self { config: gtk::glib::user_config_dir() }
    }
    pub fn gtk4_css(&self) -> PathBuf {
        self.config.join("gtk-4.0").join("gtk.css")
    }
    pub fn gtk3_css(&self) -> PathBuf {
        self.config.join("gtk-3.0").join("gtk.css")
    }
    pub fn app_dir(&self) -> PathBuf {
        self.config.join("ammonite-chrome")
    }
    pub fn backups(&self) -> PathBuf {
        self.app_dir().join("backups")
    }
    pub fn presets(&self) -> PathBuf {
        self.app_dir().join("presets")
    }
    pub fn current_json(&self) -> PathBuf {
        self.app_dir().join("current.json")
    }
}

pub fn timestamp() -> String {
    gtk::glib::DateTime::now_local()
        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "00000000-000000".into())
}

fn backup_prefix(tag: &str) -> String {
    format!("{tag}-gtk.css.")
}

/// Copy target into backups/ as <tag>-gtk.css.<timestamp>.<nn>.bak. None if target doesn't exist.
pub fn backup(paths: &Paths, target: &Path, tag: &str) -> io::Result<Option<PathBuf>> {
    if !target.exists() {
        return Ok(None);
    }
    let dir = paths.backups();
    fs::create_dir_all(&dir)?;
    let ts = timestamp();
    for n in 0..100 {
        let p = dir.join(format!("{}{ts}.{n:02}.bak", backup_prefix(tag)));
        if !p.exists() {
            fs::copy(target, &p)?;
            return Ok(Some(p));
        }
    }
    Err(io::Error::other("too many backups this second"))
}

/// Back up, then insert/replace only the managed block.
pub fn write_block(paths: &Paths, target: &Path, tag: &str, body: &str) -> io::Result<Option<PathBuf>> {
    let b = backup(paths, target, tag)?;
    let existing = fs::read_to_string(target).unwrap_or_default();
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(target, css::upsert_block(&existing, body))?;
    Ok(b)
}

/// Remove only the managed block (backing up first). Returns true if a block was removed.
pub fn clear_block(paths: &Paths, target: &Path, tag: &str) -> io::Result<bool> {
    let Ok(existing) = fs::read_to_string(target) else { return Ok(false) };
    if css::find_block(&existing).is_none() {
        return Ok(false);
    }
    backup(paths, target, tag)?;
    fs::write(target, css::remove_block(&existing))?;
    Ok(true)
}

pub fn latest_backup(paths: &Paths, tag: &str) -> Option<PathBuf> {
    let prefix = backup_prefix(tag);
    let mut v: Vec<PathBuf> = fs::read_dir(paths.backups())
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with(&prefix) && n.ends_with(".bak")
                })
                .unwrap_or(false)
        })
        .collect();
    v.sort();
    v.pop()
}

/// Restore the newest backup (the current file is backed up first).
pub fn restore_latest(paths: &Paths, target: &Path, tag: &str) -> io::Result<Option<PathBuf>> {
    let Some(latest) = latest_backup(paths, tag) else { return Ok(None) };
    backup(paths, target, tag)?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(&latest, target)?;
    Ok(Some(latest))
}

pub fn preset_file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    format!("{}.json", if s.is_empty() { "preset".into() } else { s })
}

pub fn save_preset(paths: &Paths, cfg: &ThemeConfig) -> io::Result<PathBuf> {
    fs::create_dir_all(paths.presets())?;
    let p = paths.presets().join(preset_file_name(&cfg.name));
    fs::write(&p, cfg.to_json())?;
    Ok(p)
}

pub fn list_user_presets(paths: &Paths) -> Vec<(PathBuf, ThemeConfig)> {
    let Ok(rd) = fs::read_dir(paths.presets()) else { return vec![] };
    let mut v: Vec<(PathBuf, ThemeConfig)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|p| {
            let c = ThemeConfig::from_json(&fs::read_to_string(&p).ok()?).ok()?;
            Some((p, c))
        })
        .collect();
    v.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    v
}

pub fn save_current(paths: &Paths, cfg: &ThemeConfig) -> io::Result<()> {
    fs::create_dir_all(paths.app_dir())?;
    fs::write(paths.current_json(), cfg.to_json())
}

pub fn load_current(paths: &Paths) -> Option<ThemeConfig> {
    ThemeConfig::from_json(&fs::read_to_string(paths.current_json()).ok()?).ok()
}

fn home_short(p: &Path) -> String {
    let home = gtk::glib::home_dir();
    match p.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// The Apply button: GTK4 block (+ optional GTK3 block) with backups, then optional gsettings.
pub fn apply_all(paths: &Paths, cfg: &ThemeConfig) -> Result<Vec<String>, String> {
    let mut notes = vec![];
    let t4 = paths.gtk4_css();
    let b = write_block(paths, &t4, "gtk-4.0", &css::generate_gtk4(cfg))
        .map_err(|e| format!("Could not write {}: {e}", t4.display()))?;
    notes.push(format!("Wrote {}{}", home_short(&t4), if b.is_some() { " (backup saved)" } else { "" }));
    // Keep an applied clan's dynamic light/dark block after the ammonite-chrome block.
    let _ = crate::wallpaper::keep_clan_block_last(&t4);
    if cfg.legacy.sync_gtk3 {
        let t3 = paths.gtk3_css();
        match write_block(paths, &t3, "gtk-3.0", &css::generate_gtk3(cfg)) {
            Ok(_) => notes.push(format!("Wrote {}", home_short(&t3))),
            Err(e) => notes.push(format!("GTK3 write failed: {e}")),
        }
    }
    if cfg.apply_gnome {
        let r = gsettings::apply(cfg);
        notes.push(format!("{} GNOME setting(s) changed", r.changed.len()));
        notes.extend(r.errors);
    }
    let _ = save_current(paths, cfg);
    Ok(notes)
}

/// Reset: remove the managed blocks, or restore the newest backups.
pub fn reset_all(paths: &Paths, restore: bool) -> Vec<String> {
    let mut notes = vec![];
    for (target, tag) in [(paths.gtk4_css(), "gtk-4.0"), (paths.gtk3_css(), "gtk-3.0")] {
        if restore {
            match restore_latest(paths, &target, tag) {
                Ok(Some(b)) => notes.push(format!("Restored {} from {}", home_short(&target), home_short(&b))),
                Ok(None) => {}
                Err(e) => notes.push(format!("{}: {e}", home_short(&target))),
            }
        } else {
            match clear_block(paths, &target, tag) {
                Ok(true) => notes.push(format!("Removed ammonite-chrome block from {}", home_short(&target))),
                Ok(false) => {}
                Err(e) => notes.push(format!("{}: {e}", home_short(&target))),
            }
        }
    }
    if notes.is_empty() {
        notes.push(if restore { "No backups found".into() } else { "No ammonite-chrome block to remove".into() });
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;

    fn tmp(name: &str) -> Paths {
        let d = std::env::temp_dir().join(format!("ammonite-chrome-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Paths { config: d }
    }

    #[test]
    fn apply_backs_up_and_preserves_user_css() {
        let p = tmp("apply");
        let t = p.gtk4_css();
        fs::create_dir_all(t.parent().unwrap()).unwrap();
        let user = "/* David's own */\nwindow { opacity: 1; }\n";
        fs::write(&t, user).unwrap();
        let b = write_block(&p, &t, "gtk-4.0", &css::generate_gtk4(&presets::adwaita_dark())).unwrap();
        let b = b.expect("backup created");
        assert_eq!(fs::read_to_string(&b).unwrap(), user);
        assert!(b.starts_with(p.backups()));
        let now = fs::read_to_string(&t).unwrap();
        assert!(now.starts_with(user) && now.contains(css::BEGIN));
        write_block(&p, &t, "gtk-4.0", &css::generate_gtk4(&presets::adwaita_light())).unwrap();
        let now = fs::read_to_string(&t).unwrap();
        assert_eq!(now.matches(css::BEGIN).count(), 1);
        assert!(now.contains("#fafafb"));
        assert_eq!(fs::read_dir(p.backups()).unwrap().count(), 2);
        assert!(clear_block(&p, &t, "gtk-4.0").unwrap());
        assert_eq!(fs::read_to_string(&t).unwrap(), user);
        let _ = fs::remove_dir_all(&p.config);
    }

    #[test]
    fn first_apply_without_file_makes_no_backup() {
        let p = tmp("fresh");
        let b = write_block(&p, &p.gtk4_css(), "gtk-4.0", "x {}\n").unwrap();
        assert!(b.is_none());
        assert!(fs::read_to_string(p.gtk4_css()).unwrap().contains("x {}"));
        assert!(!clear_block(&p, &p.gtk3_css(), "gtk-3.0").unwrap());
        let _ = fs::remove_dir_all(&p.config);
    }

    #[test]
    fn restore_latest_undoes_clear() {
        let p = tmp("restore");
        let t = p.gtk4_css();
        write_block(&p, &t, "gtk-4.0", "x {}\n").unwrap();
        let with_block = fs::read_to_string(&t).unwrap();
        clear_block(&p, &t, "gtk-4.0").unwrap();
        assert!(!fs::read_to_string(&t).unwrap().contains("x {}"));
        let restored = restore_latest(&p, &t, "gtk-4.0").unwrap();
        assert!(restored.is_some());
        assert_eq!(fs::read_to_string(&t).unwrap(), with_block);
        let _ = fs::remove_dir_all(&p.config);
    }

    #[test]
    fn preset_save_and_list_round_trip() {
        let p = tmp("presets");
        let mut c = presets::find("Catppuccin Mocha").unwrap();
        c.name = "My Mocha / test".into();
        let path = save_preset(&p, &c).unwrap();
        assert_eq!(path.file_name().unwrap(), "My-Mocha---test.json");
        let list = list_user_presets(&p);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].1, c);
        save_current(&p, &c).unwrap();
        assert_eq!(load_current(&p).unwrap(), c);
        let _ = fs::remove_dir_all(&p.config);
    }
}

