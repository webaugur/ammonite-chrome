use crate::model::{Geometry, ThemeConfig};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub struct Pal {
    pub window_bg: &'static str,
    pub view_bg: &'static str,
    pub header_bg: &'static str,
    pub sidebar_bg: &'static str,
    pub sidebar2_bg: &'static str,
    pub card_bg: &'static str,
    pub popover_bg: &'static str,
    pub dialog_bg: &'static str,
    pub thumb_bg: &'static str,
    pub fg: &'static str,
    pub accent_bg: &'static str,
    pub accent_fg: &'static str,
    pub accent: &'static str,
    pub destructive_bg: &'static str,
    pub destructive: &'static str,
    pub success_bg: &'static str,
    pub success: &'static str,
    pub warning_bg: &'static str,
    pub warning: &'static str,
    pub error_bg: &'static str,
    pub error: &'static str,
    pub status_fg: &'static str,
    pub warning_fg: &'static str,
    pub shade: &'static str,
    pub border: &'static str,
    pub scroll_outline: &'static str,
}

pub const ADW_DARK: Pal = Pal {
    window_bg: "#222226", view_bg: "#1d1d20", header_bg: "#2e2e32", sidebar_bg: "#2e2e32",
    sidebar2_bg: "#28282c", card_bg: "rgba(255,255,255,0.08)", popover_bg: "#36363a",
    dialog_bg: "#36363a", thumb_bg: "#39393d", fg: "#ffffff",
    accent_bg: "#3584e4", accent_fg: "#ffffff", accent: "#78aeed",
    destructive_bg: "#c01c28", destructive: "#ff7b63", success_bg: "#26a269", success: "#8ff0a4",
    warning_bg: "#cd9309", warning: "#f8e45c", error_bg: "#c01c28", error: "#ff7b63",
    status_fg: "#ffffff", warning_fg: "rgba(0,0,0,0.8)", shade: "rgba(0,0,6,0.36)",
    border: "rgba(0,0,6,0.36)", scroll_outline: "rgba(0,0,6,0.5)",
};

pub const ADW_LIGHT: Pal = Pal {
    window_bg: "#fafafb", view_bg: "#ffffff", header_bg: "#ffffff", sidebar_bg: "#ebebed",
    sidebar2_bg: "#f3f3f5", card_bg: "#ffffff", popover_bg: "#ffffff", dialog_bg: "#fafafb",
    thumb_bg: "#ffffff", fg: "rgba(0,0,6,0.8)",
    accent_bg: "#3584e4", accent_fg: "#ffffff", accent: "#0461be",
    destructive_bg: "#e01b24", destructive: "#c30000", success_bg: "#2ec27e", success: "#007c3d",
    warning_bg: "#e5a50a", warning: "#905400", error_bg: "#e01b24", error: "#c30000",
    status_fg: "#ffffff", warning_fg: "rgba(0,0,0,0.8)", shade: "rgba(0,0,6,0.07)",
    border: "rgba(0,0,6,0.07)", scroll_outline: "#ffffff",
};

pub fn palette(p: &Pal) -> BTreeMap<String, String> {
    let pairs: [(&str, &str); 42] = [
        ("accent_bg_color", p.accent_bg), ("accent_fg_color", p.accent_fg), ("accent_color", p.accent),
        ("destructive_bg_color", p.destructive_bg), ("destructive_fg_color", p.status_fg),
        ("destructive_color", p.destructive),
        ("success_bg_color", p.success_bg), ("success_fg_color", p.status_fg), ("success_color", p.success),
        ("warning_bg_color", p.warning_bg), ("warning_fg_color", p.warning_fg), ("warning_color", p.warning),
        ("error_bg_color", p.error_bg), ("error_fg_color", p.status_fg), ("error_color", p.error),
        ("window_bg_color", p.window_bg), ("window_fg_color", p.fg),
        ("view_bg_color", p.view_bg), ("view_fg_color", p.fg),
        ("headerbar_bg_color", p.header_bg), ("headerbar_fg_color", p.fg),
        ("headerbar_border_color", p.fg), ("headerbar_backdrop_color", p.window_bg),
        ("headerbar_shade_color", p.shade),
        ("sidebar_bg_color", p.sidebar_bg), ("sidebar_fg_color", p.fg),
        ("sidebar_backdrop_color", p.sidebar2_bg), ("sidebar_border_color", p.border),
        ("secondary_sidebar_bg_color", p.sidebar2_bg), ("secondary_sidebar_fg_color", p.fg),
        ("secondary_sidebar_backdrop_color", p.sidebar2_bg),
        ("card_bg_color", p.card_bg), ("card_fg_color", p.fg), ("card_shade_color", p.shade),
        ("dialog_bg_color", p.dialog_bg), ("dialog_fg_color", p.fg),
        ("popover_bg_color", p.popover_bg), ("popover_fg_color", p.fg),
        ("thumbnail_bg_color", p.thumb_bg), ("thumbnail_fg_color", p.fg),
        ("shade_color", p.shade), ("scrollbar_outline_color", p.scroll_outline),
    ];
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[allow(clippy::too_many_arguments)]
fn mk(name: &str, desc: &str, p: &Pal, scheme: &str, accent: &str, icon: Option<&str>,
      cursor: Option<&str>, gtk3: Option<&str>, geometry: Geometry) -> ThemeConfig {
    let mut c = ThemeConfig::default();
    c.name = name.into();
    c.description = desc.into();
    c.colors = palette(p);
    c.geometry = geometry;
    c.gnome.color_scheme = Some(scheme.into());
    c.gnome.accent_color = Some(accent.into());
    c.gnome.icon_theme = icon.map(Into::into);
    c.gnome.cursor_theme = cursor.map(Into::into);
    c.legacy.gtk_theme = gtk3.map(Into::into);
    c
}

const YARU_DARK: Pal = Pal {
    window_bg: "#242424", view_bg: "#1e1e1e", header_bg: "#303030", sidebar_bg: "#2a2a2a",
    sidebar2_bg: "#262626", card_bg: "rgba(255,255,255,0.06)", popover_bg: "#383838",
    dialog_bg: "#383838", thumb_bg: "#3a3a3a", fg: "#ffffff",
    accent_bg: "#e95420", accent_fg: "#ffffff", accent: "#f37a4b",
    shade: "rgba(0,0,0,0.36)", border: "rgba(0,0,0,0.4)", ..ADW_DARK
};

pub fn adwaita_dark() -> ThemeConfig {
    mk("Adwaita Dark", "Stock GNOME 50 / Libadwaita 1.9 dark palette.", &ADW_DARK,
       "prefer-dark", "blue", Some("Adwaita"), Some("Adwaita"), Some("Adwaita-dark"), Geometry::default())
}

pub fn adwaita_light() -> ThemeConfig {
    mk("Adwaita Light", "Stock GNOME 50 / Libadwaita 1.9 light palette.", &ADW_LIGHT,
       "prefer-light", "blue", Some("Adwaita"), Some("Adwaita"), Some("Adwaita"), Geometry::default())
}

pub fn builtin() -> Vec<ThemeConfig> {
    vec![
        mk("Yaru Dark (Orange)", "Ubuntu's Yaru look in dark mode: warm charcoal with Ubuntu orange.",
           &YARU_DARK, "prefer-dark", "orange", Some("Yaru-dark"), Some("Yaru"), Some("Yaru-dark"),
           Geometry::default()),
        mk("Yaru Dark (Blue)", "Tower5810's dark Yaru look with the blue accent.",
           &Pal { accent_bg: "#3584e4", accent: "#78aeed", ..YARU_DARK },
           "prefer-dark", "blue", Some("Yaru-blue-dark"), Some("Yaru"), Some("Yaru-dark"), Geometry::default()),
        adwaita_dark(),
        adwaita_light(),
        mk("GNOME 2 Classic (Clearlooks)", "Warm beige and slate, crisp borders and small radii, like GNOME 2.",
           &Pal {
               window_bg: "#edeceb", view_bg: "#ffffff", header_bg: "#e3e1de", sidebar_bg: "#f6f5f4",
               sidebar2_bg: "#efeeec", card_bg: "#ffffff", popover_bg: "#ffffff", dialog_bg: "#edeceb",
               thumb_bg: "#ffffff", fg: "#101010", accent_bg: "#86abd9", accent_fg: "#ffffff",
               accent: "#3465a4", destructive_bg: "#cc0000", destructive: "#a40000",
               success_bg: "#4e9a06", success: "#3d7a04", warning_bg: "#edd400", warning: "#8f5902",
               error_bg: "#cc0000", error: "#a40000", status_fg: "#ffffff", warning_fg: "#000000",
               shade: "rgba(0,0,0,0.12)", border: "#a8a39b", scroll_outline: "#ffffff",
           },
           "prefer-light", "blue", None, None, None,
           Geometry { window_radius: Some(4), control_radius: Some(3), headerbar_height: Some(36),
                      sidebar_border: Some(true), scrollbar_width: Some(12), flat_style: Some(false),
                      ..Geometry::default() }),
        mk("Catppuccin Mocha", "Cozy dark pastel palette (Mocha flavour, mauve accent).",
           &Pal {
               window_bg: "#1e1e2e", view_bg: "#181825", header_bg: "#11111b", sidebar_bg: "#181825",
               sidebar2_bg: "#1e1e2e", card_bg: "#313244", popover_bg: "#313244", dialog_bg: "#1e1e2e",
               thumb_bg: "#45475a", fg: "#cdd6f4", accent_bg: "#cba6f7", accent_fg: "#11111b",
               accent: "#cba6f7", destructive_bg: "#f38ba8", destructive: "#f38ba8",
               success_bg: "#a6e3a1", success: "#a6e3a1", warning_bg: "#f9e2af", warning: "#f9e2af",
               error_bg: "#f38ba8", error: "#f38ba8", status_fg: "#11111b", warning_fg: "#11111b",
               shade: "rgba(0,0,0,0.36)", border: "rgba(0,0,0,0.4)", scroll_outline: "rgba(0,0,0,0.5)",
           },
           "prefer-dark", "purple", None, None, None,
           Geometry { window_radius: Some(12), control_radius: Some(8), ..Geometry::default() }),
        mk("Nord Dark", "Cool arctic slate-blue palette (Polar Night, Frost accents).",
           &Pal {
               window_bg: "#2e3440", view_bg: "#3b4252", header_bg: "#3b4252", sidebar_bg: "#272c36",
               sidebar2_bg: "#2e3440", card_bg: "#434c5e", popover_bg: "#3b4252", dialog_bg: "#3b4252",
               thumb_bg: "#4c566a", fg: "#eceff4", accent_bg: "#5e81ac", accent_fg: "#eceff4",
               accent: "#88c0d0", destructive_bg: "#bf616a", destructive: "#bf616a",
               success_bg: "#a3be8c", success: "#a3be8c", warning_bg: "#ebcb8b", warning: "#ebcb8b",
               error_bg: "#bf616a", error: "#bf616a", status_fg: "#2e3440", warning_fg: "#2e3440",
               shade: "rgba(0,0,0,0.3)", border: "rgba(0,0,0,0.35)", scroll_outline: "rgba(0,0,0,0.5)",
           },
           "prefer-dark", "slate", None, None, None,
           Geometry { window_radius: Some(10), control_radius: Some(6), ..Geometry::default() }),
        mk("Gruvbox Dark", "Warm retro amber and brown palette.",
           &Pal {
               window_bg: "#282828", view_bg: "#1d2021", header_bg: "#32302f", sidebar_bg: "#32302f",
               sidebar2_bg: "#282828", card_bg: "#3c3836", popover_bg: "#3c3836", dialog_bg: "#32302f",
               thumb_bg: "#504945", fg: "#ebdbb2", accent_bg: "#d79921", accent_fg: "#282828",
               accent: "#fabd2f", destructive_bg: "#cc241d", destructive: "#fb4934",
               success_bg: "#98971a", success: "#b8bb26", warning_bg: "#d65d0e", warning: "#fe8019",
               error_bg: "#cc241d", error: "#fb4934", status_fg: "#fbf1c7", warning_fg: "#282828",
               shade: "rgba(0,0,0,0.4)", border: "rgba(0,0,0,0.45)", scroll_outline: "rgba(0,0,0,0.5)",
           },
           "prefer-dark", "yellow", None, None, None,
           Geometry { window_radius: Some(6), control_radius: Some(4), ..Geometry::default() }),
    ]
}

fn slug(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

pub fn find(name: &str) -> Option<ThemeConfig> {
    let want = slug(name);
    builtin().into_iter().find(|p| slug(&p.name) == want)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::all_color_keys;

    #[test]
    fn eight_presets_with_full_palettes() {
        let ps = builtin();
        assert!(ps.len() >= 8);
        for p in &ps {
            for k in all_color_keys() {
                assert!(p.colors.contains_key(k), "{} missing {}", p.name, k);
            }
            assert_eq!(p.colors.len(), all_color_keys().count());
        }
    }

    #[test]
    fn preset_json_round_trip() {
        for p in builtin() {
            let back = ThemeConfig::from_json(&p.to_json()).unwrap();
            assert_eq!(back, p);
        }
    }

    #[test]
    fn json_missing_fields_default() {
        let c = ThemeConfig::from_json(r##"{"name":"x","colors":{"accent_bg_color":"#ff0000"}}"##).unwrap();
        assert_eq!(c.name, "x");
        assert!(c.apply_gnome);
        assert_eq!(c.geometry, Geometry::default());
    }

    #[test]
    fn find_by_loose_name() {
        assert_eq!(find("yaru dark (orange)").unwrap().colors["accent_bg_color"], "#e95420");
        assert!(find("nord-dark").is_some());
        assert!(find("nope").is_none());
    }

    #[test]
    fn merge_keeps_base_gnome_values() {
        let mut base = ThemeConfig::default();
        base.gnome.font_name = Some("Ubuntu 11".into());
        base.apply_gnome = false;
        let m = find("Catppuccin Mocha").unwrap().merged_onto(&base);
        assert_eq!(m.gnome.font_name.as_deref(), Some("Ubuntu 11"));
        assert_eq!(m.gnome.accent_color.as_deref(), Some("purple"));
        assert!(!m.apply_gnome);
    }
}

