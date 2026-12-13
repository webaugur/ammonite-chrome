use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Libadwaita 1.9 (GNOME 50) named colors, grouped the way the editor shows them.
pub const COLOR_GROUPS: &[(&str, &[&str])] = &[
    ("Accents and Status", &[
        "accent_bg_color", "accent_fg_color", "accent_color",
        "destructive_bg_color", "destructive_fg_color", "destructive_color",
        "success_bg_color", "success_fg_color", "success_color",
        "warning_bg_color", "warning_fg_color", "warning_color",
        "error_bg_color", "error_fg_color", "error_color",
    ]),
    ("Window and Views", &[
        "window_bg_color", "window_fg_color", "view_bg_color", "view_fg_color",
        "headerbar_bg_color", "headerbar_fg_color", "headerbar_border_color",
        "headerbar_backdrop_color", "headerbar_shade_color",
    ]),
    ("Sidebars", &[
        "sidebar_bg_color", "sidebar_fg_color", "sidebar_backdrop_color", "sidebar_border_color",
        "secondary_sidebar_bg_color", "secondary_sidebar_fg_color", "secondary_sidebar_backdrop_color",
    ]),
    ("Cards, Dialogs, Popovers and Thumbnails", &[
        "card_bg_color", "card_fg_color", "card_shade_color", "dialog_bg_color", "dialog_fg_color",
        "popover_bg_color", "popover_fg_color", "thumbnail_bg_color", "thumbnail_fg_color",
        "shade_color", "scrollbar_outline_color",
    ]),
];

pub fn all_color_keys() -> impl Iterator<Item = &'static str> {
    COLOR_GROUPS.iter().flat_map(|(_, keys)| keys.iter().copied())
}

pub fn is_color_key(key: &str) -> bool {
    all_color_keys().any(|k| k == key)
}

/// accent_bg_color -> --accent-bg-color (Libadwaita 1.6+ CSS custom property)
pub fn css_var(key: &str) -> String {
    format!("--{}", key.replace('_', "-"))
}

pub fn pretty_label(key: &str) -> String {
    key.trim_end_matches("_color")
        .split('_')
        .map(|w| match w {
            "bg" => "Background".to_string(),
            "fg" => "Foreground".to_string(),
            w => {
                let mut c = w.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Geometry {
    pub window_radius: Option<u32>,
    pub control_radius: Option<u32>,
    pub headerbar_height: Option<u32>,
    pub sidebar_width: Option<u32>,
    pub sidebar_border: Option<bool>,
    pub scrollbar_width: Option<u32>,
    /// Some(true) = flat buttons/cards, Some(false) = subtle borders, None = stock
    pub flat_style: Option<bool>,
}

/// GNOME 50 settings (org.gnome.desktop.interface / wm.preferences). None = leave untouched.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GnomeAppearance {
    pub color_scheme: Option<String>,
    pub accent_color: Option<String>,
    pub icon_theme: Option<String>,
    pub cursor_theme: Option<String>,
    pub font_name: Option<String>,
    pub document_font_name: Option<String>,
    pub monospace_font_name: Option<String>,
    pub text_scaling_factor: Option<f64>,
    pub font_hinting: Option<String>,
    pub font_antialiasing: Option<String>,
    pub enable_animations: Option<bool>,
    pub button_layout: Option<String>,
}

/// Things that only matter to GTK3 (and older) apps.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Legacy {
    /// org.gnome.desktop.interface gtk-theme (GTK3 only; Libadwaita ignores it)
    pub gtk_theme: Option<String>,
    /// Also write a managed block to ~/.config/gtk-3.0/gtk.css
    pub sync_gtk3: bool,
    pub gtk3_extra_css: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeConfig {
    pub name: String,
    pub description: String,
    pub colors: BTreeMap<String, String>,
    pub geometry: Geometry,
    pub custom_css: String,
    pub gnome: GnomeAppearance,
    pub apply_gnome: bool,
    pub ammonite: BTreeMap<String, serde_json::Value>,
    /// org.gnome.mutter keys (Mutter tab). Only keys present here are written on Apply.
    pub mutter: BTreeMap<String, serde_json::Value>,
    pub legacy: Legacy,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            name: "Custom".into(),
            description: String::new(),
            colors: BTreeMap::new(),
            geometry: Geometry::default(),
            custom_css: String::new(),
            gnome: GnomeAppearance::default(),
            apply_gnome: true,
            ammonite: BTreeMap::new(),
            mutter: BTreeMap::new(),
            legacy: Legacy::default(),
        }
    }
}

impl ThemeConfig {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("ThemeConfig serializes")
    }
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
    /// Lay a preset over the current state: unset GNOME values and the user's
    /// apply options are kept from base.
    pub fn merged_onto(&self, base: &ThemeConfig) -> ThemeConfig {
        let mut out = self.clone();
        {
            let g = &mut out.gnome;
            let b = &base.gnome;
            macro_rules! keep {
                ($($f:ident),*) => { $( if g.$f.is_none() { g.$f = b.$f.clone(); } )* };
            }
            keep!(color_scheme, accent_color, icon_theme, cursor_theme, font_name, document_font_name,
                  monospace_font_name, text_scaling_factor, font_hinting, font_antialiasing,
                  enable_animations, button_layout);
        }
        if out.legacy.gtk_theme.is_none() {
            out.legacy.gtk_theme = base.legacy.gtk_theme.clone();
        }
        if out.legacy.gtk3_extra_css.is_empty() {
            out.legacy.gtk3_extra_css = base.legacy.gtk3_extra_css.clone();
        }
        out.legacy.sync_gtk3 = base.legacy.sync_gtk3;
        out.apply_gnome = base.apply_gnome;
        let mut am = base.ammonite.clone();
        am.extend(self.ammonite.clone());
        out.ammonite = am;
        let mut mu = base.mutter.clone();
        mu.extend(self.mutter.clone());
        out.mutter = mu;
        out
    }
}

