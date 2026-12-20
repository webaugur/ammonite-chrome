use crate::model::{all_color_keys, css_var, pretty_label, ThemeConfig, COLOR_GROUPS};
use crate::{apply, css, gsettings, presets};
use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub struct Options {
    pub preset: Option<String>,
    pub page: Option<String>,
    /// .theme pack (or legacy JSON preset) to open with
    pub load: Option<std::path::PathBuf>,
}

pub struct State {
    pub cfg: RefCell<ThemeConfig>,
    pub syncing: Cell<bool>,
    syncers: RefCell<Vec<Box<dyn Fn(&ThemeConfig)>>>,
    listeners: RefCell<Vec<Box<dyn Fn(&ThemeConfig)>>>,
    provider: gtk::CssProvider,
    toasts: adw::ToastOverlay,
    window: RefCell<Option<adw::ApplicationWindow>>,
    /// Bundled assets from a loaded .theme pack, preserved on export.
    assets: RefCell<Vec<(String, Vec<u8>)>>,
    asset_note: RefCell<Option<gtk::Label>>,
    /// Click-to-inspect registry: target key -> (page name, settings widget).
    jumps: RefCell<std::collections::HashMap<String, (String, gtk::Widget)>>,
    stack: RefCell<Option<gtk::Stack>>,
}
type S = Rc<State>;

impl State {
    fn edit(&self, f: impl FnOnce(&mut ThemeConfig)) {
        if self.syncing.get() {
            return;
        }
        f(&mut self.cfg.borrow_mut());
        self.changed();
    }
    fn changed(&self) {
        let cfg = self.cfg.borrow().clone();
        self.provider.load_from_string(&css::generate_preview(&cfg));
        for l in self.listeners.borrow().iter() {
            l(&cfg);
        }
    }
    fn load(&self, cfg: ThemeConfig) {
        *self.cfg.borrow_mut() = cfg.clone();
        self.syncing.set(true);
        for s in self.syncers.borrow().iter() {
            s(&cfg);
        }
        self.syncing.set(false);
        self.changed();
    }
    fn on_load(&self, f: impl Fn(&ThemeConfig) + 'static) {
        self.syncers.borrow_mut().push(Box::new(f));
    }
    fn on_change(&self, f: impl Fn(&ThemeConfig) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }
    fn toast(&self, msg: &str) {
        let t = adw::Toast::new(msg);
        t.set_use_markup(false);
        t.set_timeout(6);
        self.toasts.add_toast(t);
    }
    fn window(&self) -> Option<adw::ApplicationWindow> {
        self.window.borrow().clone()
    }
}

fn prow(title: &str, subtitle: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).use_markup(false).build();
    if !subtitle.is_empty() {
        r.set_subtitle(subtitle);
    }
    r
}

fn group(title: &str, desc: &str) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title(title).build();
    if !desc.is_empty() {
        g.set_description(Some(desc));
    }
    g
}

pub fn rgba_to_string(c: &gdk::RGBA) -> String {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c.alpha() >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", to(c.red()), to(c.green()), to(c.blue()))
    } else {
        format!("rgba({},{},{},{:.2})", to(c.red()), to(c.green()), to(c.blue()), c.alpha())
    }
}

fn default_rgba(key: &str) -> gdk::RGBA {
    let p = if adw::StyleManager::default().is_dark() { presets::adwaita_dark() } else { presets::adwaita_light() };
    p.colors.get(key).and_then(|v| gdk::RGBA::parse(v.as_str()).ok()).unwrap_or(gdk::RGBA::BLACK)
}

// ---------- Colors ----------

fn color_row(st: &S, key: &'static str) -> adw::ActionRow {
    let row = prow(&pretty_label(key), &css_var(key));
    let check = gtk::CheckButton::new();
    check.set_valign(gtk::Align::Center);
    check.set_tooltip_text(Some("Override this color (unchecked = inherit from Libadwaita)"));
    let value = gtk::Label::new(Some("inherit"));
    value.add_css_class("monospace");
    value.add_css_class("dim-label");
    value.set_width_chars(20);
    value.set_xalign(1.0);
    let dialog = gtk::ColorDialog::new();
    dialog.set_with_alpha(true);
    dialog.set_title(&pretty_label(key));
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_valign(gtk::Align::Center);
    let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
    reset.add_css_class("flat");
    reset.set_valign(gtk::Align::Center);
    reset.set_tooltip_text(Some("Reset (inherit from Libadwaita)"));
    st.reg(&format!("color:{key}"), "colors", &row);
    row.add_prefix(&check);
    row.add_suffix(&value);
    row.add_suffix(&button);
    row.add_suffix(&reset);

    {
        let st = st.clone();
        let button = button.clone();
        check.connect_toggled(move |c| {
            let on = c.is_active();
            let v = rgba_to_string(&button.rgba());
            st.edit(|cfg| {
                if on {
                    cfg.colors.insert(key.to_string(), v);
                } else {
                    cfg.colors.remove(key);
                }
            });
        });
    }
    {
        let st = st.clone();
        let check = check.clone();
        button.connect_rgba_notify(move |b| {
            if st.syncing.get() {
                return;
            }
            let v = rgba_to_string(&b.rgba());
            st.edit(|cfg| {
                cfg.colors.insert(key.to_string(), v);
            });
            if !check.is_active() {
                st.syncing.set(true);
                check.set_active(true);
                st.syncing.set(false);
            }
        });
    }
    {
        let st = st.clone();
        let check = check.clone();
        let button = button.clone();
        reset.connect_clicked(move |_| {
            st.syncing.set(true);
            button.set_rgba(&default_rgba(key));
            check.set_active(false);
            st.syncing.set(false);
            st.edit(|cfg| {
                cfg.colors.remove(key);
            });
        });
    }
    {
        let value = value.clone();
        st.on_change(move |cfg| match cfg.colors.get(key) {
            Some(v) => {
                value.set_text(v);
                value.remove_css_class("dim-label");
            }
            None => {
                value.set_text("inherit");
                value.add_css_class("dim-label");
            }
        });
    }
    st.on_load(move |cfg| match cfg.colors.get(key) {
        Some(v) => {
            check.set_active(true);
            if let Ok(c) = gdk::RGBA::parse(v.as_str()) {
                button.set_rgba(&c);
            }
        }
        None => {
            check.set_active(false);
            button.set_rgba(&default_rgba(key));
        }
    });
    row
}

fn colors_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let intro = group(
        "Libadwaita 1.9 Colors",
        "GNOME 50 CSS custom properties (--accent-bg-color and friends). Tick a row to override it; unticked rows inherit the stock value. Changes show in the live preview instantly and are only written on Apply.",
    );
    let clear = gtk::Button::with_label("Clear All");
    clear.set_valign(gtk::Align::Center);
    let r = prow("Clear all color overrides", "Every color goes back to inherit");
    r.add_suffix(&clear);
    {
        let st = st.clone();
        clear.connect_clicked(move |_| {
            let mut c = st.cfg.borrow().clone();
            c.colors.clear();
            st.load(c);
        });
    }
    intro.add(&r);
    page.add(&intro);
    for (title, keys) in COLOR_GROUPS {
        let g = group(title, "");
        for k in keys.iter() {
            g.add(&color_row(st, k));
        }
        page.add(&g);
    }
    debug_assert_eq!(all_color_keys().count(), 42);
    page.upcast()
}

// ---------- Chrome and geometry ----------

type GetU = fn(&ThemeConfig) -> Option<u32>;
type SetU = fn(&mut ThemeConfig, Option<u32>);
type GetB = fn(&ThemeConfig) -> Option<bool>;
type SetB = fn(&mut ThemeConfig, Option<bool>);
type GetS = fn(&ThemeConfig) -> Option<String>;
type SetS = fn(&mut ThemeConfig, Option<String>);

#[allow(clippy::too_many_arguments)]
fn opt_u32_row(st: &S, title: &str, subtitle: &str, min: f64, max: f64, dflt: u32, get: GetU, set: SetU) -> adw::ActionRow {
    let row = prow(title, subtitle);
    let check = gtk::CheckButton::new();
    check.set_valign(gtk::Align::Center);
    check.set_tooltip_text(Some("Override (unchecked = stock Libadwaita)"));
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, 1.0);
    scale.set_width_request(240);
    scale.set_draw_value(true);
    scale.set_digits(0);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_valign(gtk::Align::Center);
    scale.set_value(dflt as f64);
    row.add_prefix(&check);
    row.add_suffix(&scale);
    {
        let st = st.clone();
        let scale = scale.clone();
        check.connect_toggled(move |c| {
            let v = c.is_active().then(|| scale.value().round() as u32);
            st.edit(|cfg| set(cfg, v));
        });
    }
    {
        let st = st.clone();
        let check = check.clone();
        scale.connect_value_changed(move |s| {
            if st.syncing.get() {
                return;
            }
            let v = s.value().round() as u32;
            if !check.is_active() {
                check.set_active(true);
            }
            st.edit(|cfg| set(cfg, Some(v)));
        });
    }
    st.on_load(move |cfg| match get(cfg) {
        Some(v) => {
            check.set_active(true);
            scale.set_value(v as f64);
        }
        None => {
            check.set_active(false);
            scale.set_value(dflt as f64);
        }
    });
    row
}

fn opt_bool_row(st: &S, title: &str, subtitle: &str, dflt: bool, get: GetB, set: SetB) -> adw::ActionRow {
    let row = prow(title, subtitle);
    let check = gtk::CheckButton::new();
    check.set_valign(gtk::Align::Center);
    check.set_tooltip_text(Some("Override (unchecked = stock Libadwaita)"));
    let sw = gtk::Switch::new();
    sw.set_valign(gtk::Align::Center);
    sw.set_active(dflt);
    row.add_prefix(&check);
    row.add_suffix(&sw);
    {
        let st = st.clone();
        let sw = sw.clone();
        check.connect_toggled(move |c| {
            let v = c.is_active().then(|| sw.is_active());
            st.edit(|cfg| set(cfg, v));
        });
    }
    {
        let st = st.clone();
        let check = check.clone();
        sw.connect_active_notify(move |s| {
            if st.syncing.get() {
                return;
            }
            let v = s.is_active();
            if !check.is_active() {
                check.set_active(true);
            }
            st.edit(|cfg| set(cfg, Some(v)));
        });
    }
    st.on_load(move |cfg| match get(cfg) {
        Some(v) => {
            check.set_active(true);
            sw.set_active(v);
        }
        None => {
            check.set_active(false);
            sw.set_active(dflt);
        }
    });
    row
}

fn chrome_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group("Corners", "Tick a row to override; unticked rows keep Libadwaita's stock geometry.");
    let jr = opt_u32_row(st, "Window corner radius", "--window-radius (px)", 0.0, 24.0, 12,
        |c| c.geometry.window_radius, |c, v| c.geometry.window_radius = v);
        st.reg("chrome:window_radius", "chrome", &jr);
        g.add(&jr);
    let jr = opt_u32_row(st, "Control, button and card radius", "buttons, entries, dropdowns, cards, boxed lists (px)", 0.0, 16.0, 8,
        |c| c.geometry.control_radius, |c, v| c.geometry.control_radius = v);
        st.reg("chrome:control_radius", "chrome", &jr);
        g.add(&jr);
    page.add(&g);
    let g = group("Headerbar", "");
    let jr = opt_u32_row(st, "Headerbar height", "28 px = compact, 47 px = stock", 28.0, 52.0, 47,
        |c| c.geometry.headerbar_height, |c, v| c.geometry.headerbar_height = v);
        st.reg("chrome:headerbar_height", "chrome", &jr);
        g.add(&jr);
    page.add(&g);
    let g = group("Sidebar", "");
    let jr = opt_u32_row(st, "Sidebar minimum width", "split-view sidebar pane (px)", 120.0, 360.0, 220,
        |c| c.geometry.sidebar_width, |c, v| c.geometry.sidebar_width = v);
        st.reg("chrome:sidebar_width", "chrome", &jr);
        g.add(&jr);
    let jr = opt_bool_row(st, "Sidebar border", "Off = hide the sidebar divider line", true,
        |c| c.geometry.sidebar_border, |c, v| c.geometry.sidebar_border = v);
        st.reg("chrome:sidebar_border", "chrome", &jr);
        g.add(&jr);
    page.add(&g);
    let g = group("Scrollbars", "");
    let jr = opt_u32_row(st, "Scrollbar slider width", "px", 4.0, 16.0, 8,
        |c| c.geometry.scrollbar_width, |c, v| c.geometry.scrollbar_width = v);
        st.reg("chrome:scrollbar_width", "chrome", &jr);
        g.add(&jr);
    page.add(&g);
    let g = group("Surfaces", "");
    let jr = opt_bool_row(st, "Flat buttons and cards", "On = flat, Off = subtle 1px borders (classic look)", true,
        |c| c.geometry.flat_style, |c, v| c.geometry.flat_style = v);
        st.reg("chrome:flat_style", "chrome", &jr);
        g.add(&jr);
    page.add(&g);
    page.upcast()
}

// ---------- GNOME 50 ----------

fn combo_row(st: &S, title: &str, subtitle: &str, options: &[String], get: GetS, set: SetS) -> adw::ComboRow {
    let strs: Vec<&str> = options.iter().map(|s| s.as_str()).collect();
    let list = gtk::StringList::new(&strs);
    let row = adw::ComboRow::builder().title(title).use_markup(false).model(&list).build();
    if !subtitle.is_empty() {
        row.set_subtitle(subtitle);
    }
    {
        let st = st.clone();
        let list = list.clone();
        row.connect_selected_notify(move |r| {
            if st.syncing.get() {
                return;
            }
            if let Some(s) = list.string(r.selected()) {
                st.edit(|c| set(c, Some(s.to_string())));
            }
        });
    }
    {
        let row = row.clone();
        st.on_load(move |cfg| {
            if let Some(v) = get(cfg) {
                let n = list.n_items();
                let idx = (0..n).find(|i| list.string(*i).map(|s| s == v.as_str()).unwrap_or(false));
                let idx = idx.unwrap_or_else(|| {
                    list.append(&v);
                    n
                });
                row.set_selected(idx);
            }
        });
    }
    row
}

fn font_row(st: &S, title: &str, subtitle: &str, get: GetS, set: SetS) -> adw::ActionRow {
    let row = prow(title, subtitle);
    let btn = gtk::FontDialogButton::new(Some(gtk::FontDialog::new()));
    btn.set_valign(gtk::Align::Center);
    btn.set_use_font(true);
    row.add_suffix(&btn);
    {
        let st = st.clone();
        btn.connect_font_desc_notify(move |b| {
            if st.syncing.get() {
                return;
            }
            if let Some(d) = b.font_desc() {
                let s = d.to_str().to_string();
                st.edit(|c| set(c, Some(s)));
            }
        });
    }
    st.on_load(move |cfg| {
        if let Some(v) = get(cfg) {
            btn.set_font_desc(&pango::FontDescription::from_string(&v));
        }
    });
    row
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn gnome_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();

    let g = group("Apply Behavior", "Everything on this page is read from your current settings and only written when you press Apply.");
    let sw = adw::SwitchRow::builder()
        .title("Apply GNOME Appearance settings on Apply")
        .subtitle("Off = Apply only writes CSS (gtk.css); gsettings are left alone")
        .use_markup(false)
        .build();
    {
        let st = st.clone();
        sw.connect_active_notify(move |s| {
            let v = s.is_active();
            st.edit(|c| c.apply_gnome = v);
        });
    }
    {
        let sw = sw.clone();
        st.on_load(move |c| sw.set_active(c.apply_gnome));
    }
    g.add(&sw);
    page.add(&g);

    let g = group("Style", "org.gnome.desktop.interface");
    g.add(&combo_row(st, "Color scheme", "color-scheme", &strings(&["default", "prefer-dark", "prefer-light"]),
        |c| c.gnome.color_scheme.clone(), |c, v| c.gnome.color_scheme = v));
    g.add(&combo_row(st, "Accent color", "accent-color",
        &strings(&["blue", "teal", "green", "yellow", "orange", "red", "pink", "purple", "slate"]),
        |c| c.gnome.accent_color.clone(), |c, v| c.gnome.accent_color = v));
    let anim = adw::SwitchRow::builder().title("Animations").subtitle("enable-animations").use_markup(false).build();
    {
        let st = st.clone();
        anim.connect_active_notify(move |s| {
            let v = s.is_active();
            st.edit(|c| c.gnome.enable_animations = Some(v));
        });
    }
    {
        let anim = anim.clone();
        st.on_load(move |c| {
            if let Some(v) = c.gnome.enable_animations {
                anim.set_active(v);
            }
        });
    }
    g.add(&anim);
    page.add(&g);

    let g = group("Icons and Cursor", "Themes found in /usr/share/icons, ~/.local/share/icons and ~/.icons");
    g.add(&combo_row(st, "Icon theme", "icon-theme", &gsettings::icon_themes(),
        |c| c.gnome.icon_theme.clone(), |c, v| c.gnome.icon_theme = v));
    g.add(&combo_row(st, "Cursor theme", "cursor-theme", &gsettings::cursor_themes(),
        |c| c.gnome.cursor_theme.clone(), |c, v| c.gnome.cursor_theme = v));
    page.add(&g);

    let g = group("Fonts", "");
    g.add(&font_row(st, "Interface font", "font-name", |c| c.gnome.font_name.clone(), |c, v| c.gnome.font_name = v));
    g.add(&font_row(st, "Document font", "document-font-name",
        |c| c.gnome.document_font_name.clone(), |c, v| c.gnome.document_font_name = v));
    g.add(&font_row(st, "Monospace font", "monospace-font-name",
        |c| c.gnome.monospace_font_name.clone(), |c, v| c.gnome.monospace_font_name = v));
    let scale = adw::SpinRow::with_range(0.5, 3.0, 0.05);
    scale.set_title("Text scaling factor");
    scale.set_subtitle("text-scaling-factor");
    scale.set_use_markup(false);
    scale.set_digits(2);
    {
        let st = st.clone();
        scale.connect_value_notify(move |s| {
            let v = (s.value() * 100.0).round() / 100.0;
            st.edit(|c| c.gnome.text_scaling_factor = Some(v));
        });
    }
    {
        let scale = scale.clone();
        st.on_load(move |c| {
            if let Some(v) = c.gnome.text_scaling_factor {
                scale.set_value(v);
            }
        });
    }
    g.add(&scale);
    g.add(&combo_row(st, "Hinting", "font-hinting", &strings(&["none", "slight", "medium", "full"]),
        |c| c.gnome.font_hinting.clone(), |c, v| c.gnome.font_hinting = v));
    g.add(&combo_row(st, "Antialiasing", "font-antialiasing", &strings(&["none", "grayscale", "rgba"]),
        |c| c.gnome.font_antialiasing.clone(), |c, v| c.gnome.font_antialiasing = v));
    page.add(&g);

    let g = group("Window Buttons", "org.gnome.desktop.wm.preferences button-layout");
    let layouts = strings(&[
        "appmenu:minimize,maximize,close",
        ":minimize,maximize,close",
        ":close",
        "close,minimize,maximize:",
        "close:",
        "menu:minimize,maximize,close",
    ]);
    let combo = combo_row(st, "Layout preset", "right side, left side, or close only", &layouts,
        |c| c.gnome.button_layout.clone(), |c, v| c.gnome.button_layout = v);
    let entry = adw::EntryRow::builder().title("Custom button-layout string").use_markup(false).build();
    {
        let st = st.clone();
        entry.connect_changed(move |e| {
            let v = e.text().to_string();
            st.edit(|c| c.gnome.button_layout = Some(v));
        });
    }
    {
        let entry = entry.clone();
        let st2 = st.clone();
        combo.connect_selected_notify(move |_| {
            let v = st2.cfg.borrow().gnome.button_layout.clone().unwrap_or_default();
            if entry.text() != v {
                let was = st2.syncing.replace(true);
                entry.set_text(&v);
                st2.syncing.set(was);
            }
        });
    }
    {
        let entry = entry.clone();
        st.on_load(move |c| entry.set_text(c.gnome.button_layout.as_deref().unwrap_or("")));
    }
    st.reg("gnome:button_layout", "gnome", &combo);
    g.add(&combo);
    g.add(&entry);
    page.add(&g);

    let keys = gsettings::ammonite_keys();
    let g = group("Ammonite", gsettings::AMMONITE);
    if keys.is_empty() {
        g.add(&prow("Ammonite schema not installed", "com.webaugur.ammonite.preferences was not found on this machine"));
    }
    for k in keys {
        let key = k.key.clone();
        match k.kind {
            gsettings::AKind::Bool => {
                let row = adw::SwitchRow::builder().title(k.key.as_str()).subtitle(k.summary.as_str()).use_markup(false).build();
                {
                    let st = st.clone();
                    let key = key.clone();
                    row.connect_active_notify(move |r| {
                        let v = r.is_active();
                        st.edit(|c| {
                            c.ammonite.insert(key.clone(), serde_json::Value::Bool(v));
                        });
                    });
                }
                {
                    let row = row.clone();
                    st.on_load(move |c| {
                        if let Some(serde_json::Value::Bool(b)) = c.ammonite.get(&key) {
                            row.set_active(*b);
                        }
                    });
                }
                g.add(&row);
            }
            gsettings::AKind::Enum(vals) => {
                let strs: Vec<&str> = vals.iter().map(|s| s.as_str()).collect();
                let list = gtk::StringList::new(&strs);
                let row = adw::ComboRow::builder().title(k.key.as_str()).subtitle(k.summary.as_str()).use_markup(false).model(&list).build();
                {
                    let st = st.clone();
                    let key = key.clone();
                    let vals = vals.clone();
                    row.connect_selected_notify(move |r| {
                        if let Some(v) = vals.get(r.selected() as usize) {
                            let v = v.clone();
                            st.edit(|c| {
                                c.ammonite.insert(key.clone(), serde_json::Value::String(v));
                            });
                        }
                    });
                }
                {
                    let row = row.clone();
                    st.on_load(move |c| {
                        if let Some(serde_json::Value::String(s)) = c.ammonite.get(&key) {
                            if let Some(i) = vals.iter().position(|v| v == s) {
                                row.set_selected(i as u32);
                            }
                        }
                    });
                }
                g.add(&row);
            }
        }
    }
    page.add(&g);
    page.upcast()
}

// ---------- Mutter (org.gnome.mutter) ----------

fn mutter_bool_row(st: &S, key: &'static str, title: &str, subtitle: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).use_markup(false).build();
    {
        let st = st.clone();
        row.connect_active_notify(move |r| {
            let v = r.is_active();
            st.edit(|c| {
                c.mutter.insert(key.to_string(), serde_json::Value::Bool(v));
            });
        });
    }
    {
        let row = row.clone();
        st.on_load(move |c| {
            if let Some(serde_json::Value::Bool(b)) = c.mutter.get(key) {
                row.set_active(*b);
            }
        });
    }
    row
}

fn mutter_spin_row(st: &S, key: &'static str, title: &str, subtitle: &str, min: f64, max: f64, step: f64) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(min, max, step);
    row.set_title(title);
    row.set_subtitle(subtitle);
    row.set_use_markup(false);
    row.set_digits(0);
    {
        let st = st.clone();
        row.connect_value_notify(move |r| {
            let v = r.value().round() as i64;
            st.edit(|c| {
                c.mutter.insert(key.to_string(), serde_json::Value::from(v));
            });
        });
    }
    {
        let row = row.clone();
        st.on_load(move |c| {
            if let Some(v) = c.mutter.get(key).and_then(|v| v.as_i64()) {
                row.set_value(v as f64);
            }
        });
    }
    row
}

fn mutter_entry_row(st: &S, key: &'static str, title: &str) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title(title).use_markup(false).build();
    {
        let st = st.clone();
        row.connect_changed(move |e| {
            let v = e.text().to_string();
            st.edit(|c| {
                c.mutter.insert(key.to_string(), serde_json::Value::String(v));
            });
        });
    }
    {
        let row = row.clone();
        st.on_load(move |c| {
            if let Some(v) = c.mutter.get(key).and_then(|v| v.as_str()) {
                if row.text() != v {
                    row.set_text(v);
                }
            }
        });
    }
    row
}

fn mutter_flags(c: &ThemeConfig) -> Vec<String> {
    c.mutter
        .get("experimental-features")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn mutter_flag_row(st: &S, flag: &str) -> adw::SwitchRow {
    let note = if flag == "kms-modifiers" || flag == "autoclose-xwayland" {
        " (takes effect after logging out and back in)"
    } else {
        ""
    };
    let row = adw::SwitchRow::builder()
        .title(flag)
        .subtitle(format!("experimental-features: {flag}{note}"))
        .use_markup(false)
        .build();
    {
        let st = st.clone();
        let flag = flag.to_string();
        row.connect_active_notify(move |r| {
            if st.syncing.get() {
                return;
            }
            let want = r.is_active();
            st.edit(|c| {
                let mut f = mutter_flags(c);
                let has = f.iter().any(|x| *x == flag);
                if want && !has {
                    f.push(flag.clone());
                } else if !want && has {
                    f.retain(|x| *x != flag);
                }
                c.mutter.insert(
                    "experimental-features".into(),
                    serde_json::Value::Array(f.into_iter().map(serde_json::Value::String).collect()),
                );
            });
        });
    }
    {
        let row = row.clone();
        let flag = flag.to_string();
        st.on_load(move |c| row.set_active(mutter_flags(c).iter().any(|x| *x == flag)));
    }
    row
}

fn mutter_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    if !gsettings::mutter_available() {
        let g = group("Mutter", "org.gnome.mutter");
        g.add(&prow("Mutter schema not installed", "org.gnome.mutter was not found on this machine"));
        page.add(&g);
        return page.upcast();
    }

    let g = group(
        "Window Placement &amp; Behavior",
        "org.gnome.mutter. Values are read from your current settings, saved with the theme, and written only when you press Apply (with GNOME settings enabled on the GNOME tab).",
    );
    let rows: [(&str, &str, &str); 4] = [
        ("attach-modal-dialogs", "Attach Modal Dialogs",
         "attach-modal-dialogs: on = dialogs attached to the parent titlebar; off = separate windows (Ammonite default)"),
        ("center-new-windows", "Center New Windows", "center-new-windows"),
        ("auto-maximize", "Auto-Maximize Nearly Screen-Sized Windows", "auto-maximize"),
        ("edge-tiling", "Edge Tiling", "edge-tiling: dropping a window on a screen edge tiles or maximizes it"),
    ];
    for (k, t, sub) in rows {
        if gsettings::mutter_has_key(k) {
            g.add(&mutter_bool_row(st, k, t, sub));
        }
    }
    if gsettings::mutter_has_key("draggable-border-width") {
        g.add(&mutter_spin_row(st, "draggable-border-width", "Draggable Border Width",
            "draggable-border-width: total draggable border in pixels (0-64)", 0.0, 64.0, 1.0));
    }
    if gsettings::mutter_has_key("focus-change-on-pointer-rest") {
        g.add(&mutter_bool_row(st, "focus-change-on-pointer-rest", "Change Focus Only When the Pointer Stops",
            "focus-change-on-pointer-rest: only for sloppy/mouse focus modes"));
    }
    page.add(&g);

    let g = group("Workspaces", "org.gnome.mutter");
    if gsettings::mutter_has_key("dynamic-workspaces") {
        g.add(&mutter_bool_row(st, "dynamic-workspaces", "Dynamic Workspaces",
            "dynamic-workspaces: off = fixed number (org.gnome.desktop.wm.preferences num-workspaces)"));
    }
    if gsettings::mutter_has_key("workspaces-only-on-primary") {
        g.add(&mutter_bool_row(st, "workspaces-only-on-primary", "Workspaces Only on Primary Display", "workspaces-only-on-primary"));
    }
    page.add(&g);

    let g = group("Display, Input &amp; Responsiveness", "org.gnome.mutter");
    for f in gsettings::mutter_experimental_flags() {
        g.add(&mutter_flag_row(st, &f));
    }
    if gsettings::mutter_has_key("check-alive-timeout") {
        g.add(&mutter_spin_row(st, "check-alive-timeout", "Not-Responding Timeout (ms)",
            "check-alive-timeout: milliseconds before an unresponsive window is reported; 0 disables", 0.0, 120000.0, 500.0));
    }
    if gsettings::mutter_has_key("overlay-key") {
        g.add(&mutter_entry_row(st, "overlay-key", "Overlay Key (overlay-key, default Super)"));
    }
    if gsettings::mutter_has_key("locate-pointer-key") {
        g.add(&mutter_entry_row(st, "locate-pointer-key", "Locate Pointer Key (locate-pointer-key, default Control_L)"));
    }
    if gsettings::mutter_has_key("output-luminance") {
        g.add(&prow("Output Luminance (read-only)",
            "output-luminance holds raw a(ssssud) per-output calibration tuples; managed by display settings, not stored in themes"));
    }
    page.add(&g);
    page.upcast()
}

// ---------- Presets ----------

fn file_filter(name: &str, patterns: &[&str]) -> gio::ListStore {
    let f = gtk::FileFilter::new();
    f.set_name(Some(name));
    for p in patterns {
        f.add_pattern(p);
    }
    let store = gio::ListStore::new::<gtk::FileFilter>();
    store.append(&f);
    store
}

impl State {
    fn update_asset_note(&self) {
        if let Some(l) = self.asset_note.borrow().as_ref() {
            let n = self.assets.borrow().iter().filter(|(p, _)| p.starts_with("assets/")).count();
            l.set_visible(n > 0);
            l.set_text(&format!(
                "This theme includes {n} bundled asset(s) (wallpapers, icons, sounds, ...). They are kept when you export it again; installing them is not supported yet."
            ));
        }
    }
}

fn presets_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group("Built-in Presets", "Loading a preset only changes the editor and preview. Nothing is written until Apply.");
    for p in presets::builtin() {
        let row = prow(&p.name, &p.description);
        let b = gtk::Button::with_label("Load");
        b.set_valign(gtk::Align::Center);
        let st2 = st.clone();
        b.connect_clicked(move |_| {
            let merged = p.merged_onto(&st2.cfg.borrow());
            st2.load(merged);
            st2.toast(&format!("Loaded preset {}", p.name));
        });
        row.add_suffix(&b);
        row.set_activatable_widget(Some(&b));
        g.add(&row);
    }
    page.add(&g);

    let user = group("Your Presets", "~/.config/ammonite-chrome/presets");
    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::new(RefCell::new(vec![]));
    let refresh: Rc<dyn Fn()> = {
        let user = user.clone();
        let rows = rows.clone();
        let st = st.clone();
        Rc::new(move || {
            for r in rows.borrow_mut().drain(..) {
                user.remove(&r);
            }
            let list = apply::list_user_presets(&apply::Paths::from_env());
            if list.is_empty() {
                let r = prow("No saved presets yet", "Use Save Preset below");
                user.add(&r);
                rows.borrow_mut().push(r);
            }
            for (path, cfg) in list {
                let r = prow(&cfg.name, &path.display().to_string());
                let b = gtk::Button::with_label("Load");
                b.set_valign(gtk::Align::Center);
                let st2 = st.clone();
                b.connect_clicked(move |_| {
                    let merged = cfg.merged_onto(&st2.cfg.borrow());
                    st2.load(merged);
                    st2.toast(&format!("Loaded preset {}", cfg.name));
                });
                r.add_suffix(&b);
                user.add(&r);
                rows.borrow_mut().push(r);
            }
        })
    };
    refresh();
    page.add(&user);

    let g = group("Save, Load and Export", "");
    let name = adw::EntryRow::builder().title("Preset name").use_markup(false).build();
    let save = gtk::Button::with_label("Save Preset");
    save.set_valign(gtk::Align::Center);
    name.add_suffix(&save);
    {
        let name = name.clone();
        st.on_load(move |c| name.set_text(&c.name));
    }
    {
        let st = st.clone();
        let name = name.clone();
        let refresh = refresh.clone();
        save.connect_clicked(move |_| {
            let n = name.text().trim().to_string();
            if !n.is_empty() {
                st.edit(|c| c.name = n);
            }
            let cfg = st.cfg.borrow().clone();
            match apply::save_preset(&apply::Paths::from_env(), &cfg) {
                Ok(p) => st.toast(&format!("Saved {}", p.display())),
                Err(e) => st.toast(&format!("Save failed: {e}")),
            }
            refresh();
        });
    }
    g.add(&name);

    let load = gtk::Button::with_label("Load .theme...");
    load.set_valign(gtk::Align::Center);
    let export = gtk::Button::with_label("Export .theme...");
    export.set_valign(gtk::Align::Center);
    export.add_css_class("suggested-action");
    let r = prow(
        "Theme packs",
        "A .theme file is a ZIP pack with every setting (and optional bundled assets). Plain JSON presets also load. Nothing is written until Apply.",
    );
    r.add_suffix(&load);
    r.add_suffix(&export);
    {
        let st = st.clone();
        load.connect_clicked(move |_| {
            let st = st.clone();
            glib::spawn_future_local(async move {
                let d = gtk::FileDialog::builder()
                    .title("Load .theme")
                    .filters(&file_filter("Theme packs (*.theme, *.json)", &["*.theme", "*.json"]))
                    .build();
                let Ok(file) = d.open_future(st.window().as_ref()).await else { return };
                let Some(path) = file.path() else { return };
                match crate::pack::load(&path) {
                    Ok(p) => {
                        let n = p.asset_count();
                        let mut cfg = if p.legacy_json { p.theme.merged_onto(&st.cfg.borrow()) } else { p.theme };
                        if cfg.name.is_empty() || cfg.name == "Custom" {
                            if let Some(stem) = path.file_stem() {
                                cfg.name = stem.to_string_lossy().to_string();
                            }
                        }
                        *st.assets.borrow_mut() = p.assets;
                        st.load(cfg);
                        st.update_asset_note();
                        st.toast(&format!(
                            "Loaded {}{}",
                            path.display(),
                            if n > 0 { format!(" ({n} bundled asset(s) kept)") } else { String::new() }
                        ));
                    }
                    Err(e) => st.toast(&format!("Load failed: {e}")),
                }
            });
        });
    }
    {
        let st = st.clone();
        export.connect_clicked(move |_| {
            let st = st.clone();
            glib::spawn_future_local(async move {
                let cfg = st.cfg.borrow().clone();
                let d = gtk::FileDialog::builder()
                    .title("Export .theme")
                    .initial_name(crate::pack::theme_file_name(&cfg.name))
                    .filters(&file_filter("Theme pack (*.theme)", &["*.theme"]))
                    .build();
                let Ok(file) = d.save_future(st.window().as_ref()).await else { return };
                let Some(mut path) = file.path() else { return };
                if path.extension().is_none() {
                    path.set_extension("theme");
                }
                let pack = crate::pack::ThemePack { theme: cfg, assets: st.assets.borrow().clone(), legacy_json: false };
                match crate::pack::save(&path, &pack) {
                    Ok(()) => st.toast(&format!("Exported {}", path.display())),
                    Err(e) => st.toast(&format!("Export failed: {e}")),
                }
            });
        });
    }
    g.add(&r);
    let note = gtk::Label::new(None);
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    note.set_visible(false);
    g.add(&note);
    *st.asset_note.borrow_mut() = Some(note);
    st.update_asset_note();
    page.add(&g);
    page.upcast()
}

// ---------- Text pages ----------

fn text_view(editable: bool) -> (gtk::ScrolledWindow, gtk::TextView) {
    let tv = gtk::TextView::new();
    tv.set_monospace(true);
    tv.set_editable(editable);
    tv.set_cursor_visible(editable);
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.set_top_margin(8);
    tv.set_bottom_margin(8);
    tv.set_left_margin(8);
    tv.set_right_margin(8);
    let sw = gtk::ScrolledWindow::new();
    sw.set_child(Some(&tv));
    sw.set_vexpand(true);
    sw.add_css_class("card");
    (sw, tv)
}

fn buffer_text(tv: &gtk::TextView) -> String {
    let b = tv.buffer();
    b.text(&b.start_iter(), &b.end_iter(), false).to_string()
}

fn text_page(title: &str, desc: &str) -> gtk::Box {
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bx.set_margin_top(18);
    bx.set_margin_bottom(18);
    bx.set_margin_start(18);
    bx.set_margin_end(18);
    let t = gtk::Label::new(Some(title));
    t.add_css_class("title-3");
    t.set_xalign(0.0);
    let d = gtk::Label::new(Some(desc));
    d.set_wrap(true);
    d.set_xalign(0.0);
    d.add_css_class("dim-label");
    bx.append(&t);
    bx.append(&d);
    bx
}

fn custom_css_page(st: &S) -> gtk::Widget {
    let bx = text_page(
        "Custom CSS",
        "Raw GTK4 CSS appended inside the managed block of ~/.config/gtk-4.0/gtk.css on Apply. It is not applied to the live preview, because unscoped CSS would restyle this editor too.",
    );
    let (sw, tv) = text_view(true);
    {
        let st = st.clone();
        let tv2 = tv.clone();
        tv.buffer().connect_changed(move |_| {
            let s = buffer_text(&tv2);
            st.edit(|c| c.custom_css = s);
        });
    }
    st.on_load(move |c| {
        if buffer_text(&tv) != c.custom_css {
            tv.buffer().set_text(&c.custom_css);
        }
    });
    bx.append(&sw);
    bx.upcast()
}

fn generated_page(st: &S) -> gtk::Widget {
    let bx = text_page(
        "Generated CSS",
        "Exactly what Apply writes between the markers in ~/.config/gtk-4.0/gtk.css. CSS outside the markers is never touched.",
    );
    let (sw, tv) = text_view(false);
    let copy = gtk::Button::with_label("Copy to Clipboard");
    copy.set_halign(gtk::Align::Start);
    {
        let tv = tv.clone();
        copy.connect_clicked(move |b| b.clipboard().set_text(&buffer_text(&tv)));
    }
    st.on_change(move |c| tv.buffer().set_text(&css::wrap_block(&css::generate_gtk4(c))));
    bx.append(&copy);
    bx.append(&sw);
    bx.upcast()
}

fn legacy_page(st: &S) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group(
        "Legacy GTK3 Theme",
        "Only GTK3 (and older) apps use these. GNOME 50 / Libadwaita apps ignore gtk-theme and ~/.config/gtk-3.0.",
    );
    g.add(&combo_row(st, "GTK3 theme", "org.gnome.desktop.interface gtk-theme (from /usr/share/themes, ~/.local/share/themes, ~/.themes)",
        &gsettings::gtk_themes(), |c| c.legacy.gtk_theme.clone(), |c, v| c.legacy.gtk_theme = v));
    let sync = adw::SwitchRow::builder()
        .title("Also sync to ~/.config/gtk-3.0/gtk.css")
        .subtitle("Writes the same colors as @define-color (plus GTK3 theme_* names) in a delimited block, with a backup")
        .use_markup(false)
        .build();
    {
        let st = st.clone();
        sync.connect_active_notify(move |s| {
            let v = s.is_active();
            st.edit(|c| c.legacy.sync_gtk3 = v);
        });
    }
    {
        let sync = sync.clone();
        st.on_load(move |c| sync.set_active(c.legacy.sync_gtk3));
    }
    g.add(&sync);
    page.add(&g);

    let g = group("Extra GTK3-only CSS", "Appended inside the GTK3 managed block only.");
    let (sw, tv) = text_view(true);
    sw.set_height_request(120);
    {
        let st = st.clone();
        let tv2 = tv.clone();
        tv.buffer().connect_changed(move |_| {
            let s = buffer_text(&tv2);
            st.edit(|c| c.legacy.gtk3_extra_css = s);
        });
    }
    st.on_load(move |c| {
        if buffer_text(&tv) != c.legacy.gtk3_extra_css {
            tv.buffer().set_text(&c.legacy.gtk3_extra_css);
        }
    });
    g.add(&sw);
    page.add(&g);

    let g = group("Generated GTK3 Block", "What Apply writes to ~/.config/gtk-3.0/gtk.css when sync is on.");
    let (sw, tv) = text_view(false);
    sw.set_height_request(280);
    st.on_change(move |c| tv.buffer().set_text(&css::wrap_block(&css::generate_gtk3(c))));
    g.add(&sw);
    page.add(&g);
    page.upcast()
}

// ---------- Live preview ----------

fn icon_button(icon: &str) -> gtk::Button {
    gtk::Button::from_icon_name(icon)
}

fn linked(children: &[gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.add_css_class("linked");
    for c in children {
        b.append(c);
    }
    b
}

fn pill(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("ac-pill");
    l.add_css_class(class);
    l
}

fn section(title: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(title));
    l.add_css_class("heading");
    l.set_xalign(0.0);
    l
}

fn build_preview(st: &S) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 6);
    outer.set_margin_top(12);
    outer.set_margin_bottom(12);
    outer.set_margin_start(12);
    outer.set_margin_end(12);
    let heading = gtk::Label::new(Some("Live Preview"));
    heading.add_css_class("title-4");
    heading.set_xalign(0.0);
    let note = gtk::Label::new(Some("Click any element to jump to its setting. Nothing is written until Apply."));
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    note.set_xalign(0.0);
    note.set_wrap(true);
    outer.append(&heading);
    outer.append(&note);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("ac-preview");
    root.set_overflow(gtk::Overflow::Hidden);
    root.set_vexpand(true);

    // headerbar
    let hb = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    hb.add_css_class("ac-headerbar");
    hb.append(&linked(&[icon_button("go-previous-symbolic").upcast(), icon_button("go-next-symbolic").upcast()]));
    let crumbs: Vec<gtk::Widget> = ["user", "Documents", "Grok_Automation"]
        .iter()
        .map(|s| gtk::Button::with_label(s).upcast())
        .collect();
    hb.append(&linked(&crumbs));
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    hb.append(&spacer);
    let search = icon_button("system-search-symbolic");
    search.add_css_class("flat");
    let menu = icon_button("open-menu-symbolic");
    menu.add_css_class("flat");
    hb.append(&search);
    hb.append(&menu);
    let mut wincontrols: Vec<gtk::Button> = vec![];
    for icon in ["window-minimize-symbolic", "window-maximize-symbolic", "window-close-symbolic"] {
        let b = icon_button(icon);
        b.add_css_class("circular");
        b.add_css_class("ac-wincontrol");
        b.set_valign(gtk::Align::Center);
        hb.append(&b);
        wincontrols.push(b);
    }
    for c in crumbs.iter().chain([&search.clone().upcast::<gtk::Widget>(), &menu.clone().upcast::<gtk::Widget>()]) {
        inspect_button(st, c.downcast_ref::<gtk::Button>().unwrap(), "headerbar", "Click to edit Headerbar colors");
    }
    for c in hb.first_child().into_iter().flat_map(|nav| {
        let mut v = vec![];
        let mut x = nav.first_child();
        while let Some(w) = x { v.push(w.clone()); x = w.next_sibling(); }
        v
    }) {
        if let Some(b) = c.downcast_ref::<gtk::Button>() {
            inspect_button(st, b, "headerbar", "Click to edit Headerbar colors");
        }
    }
    for b in &wincontrols {
        inspect_button(st, b, "window-controls", "Click to edit the window button layout");
    }
    inspect(st, &hb, "headerbar", "Click to edit Headerbar colors");
    root.append(&hb);

    // body
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    let side = gtk::Box::new(gtk::Orientation::Vertical, 4);
    side.add_css_class("ac-sidebar");
    let places = gtk::Label::new(Some("Places"));
    places.add_css_class("heading");
    places.set_xalign(0.0);
    places.set_margin_start(12);
    places.set_margin_top(10);
    side.append(&places);
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    for (icon, name) in [
        ("user-home-symbolic", "Home"),
        ("document-open-recent-symbolic", "Recent"),
        ("starred-symbolic", "Starred"),
        ("user-trash-symbolic", "Trash"),
    ] {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        r.append(&gtk::Image::from_icon_name(icon));
        r.append(&gtk::Label::new(Some(name)));
        list.append(&r);
    }
    list.select_row(list.row_at_index(0).as_ref());
    side.append(&list);
    inspect(st, &side, "sidebar", "Click to edit Sidebar colors");
    body.append(&side);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(14);
    content.set_margin_bottom(14);
    content.set_margin_start(14);
    content.set_margin_end(14);

    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_max_children_per_line(6);
    flow.set_min_children_per_line(3);
    flow.set_column_spacing(8);
    flow.set_row_spacing(8);
    for (icon, name, thumb) in [
        ("folder", "Desktop", false),
        ("folder-documents", "Documents", false),
        ("folder-music", "Music", false),
        ("folder-pictures", "Pictures", false),
        ("text-x-generic", "notes.txt", false),
        ("image-x-generic", "wallpaper.png", true),
    ] {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("card");
        card.set_size_request(104, 0);
        let img = gtk::Image::from_icon_name(icon);
        img.set_pixel_size(48);
        img.set_margin_top(10);
        if thumb {
            let t = gtk::Box::new(gtk::Orientation::Vertical, 0);
            t.add_css_class("ac-thumb");
            t.set_halign(gtk::Align::Center);
            t.set_margin_top(6);
            img.set_margin_top(0);
            t.append(&img);
            card.append(&t);
        } else {
            card.append(&img);
        }
        let l = gtk::Label::new(Some(name));
        l.set_margin_bottom(8);
        l.set_ellipsize(pango::EllipsizeMode::End);
        card.append(&l);
        inspect(st, &card, "card", "Click to edit Card colors");
        flow.insert(&card, -1);
    }
    content.append(&section("Folders and files"));
    content.append(&flow);

    content.append(&section("Buttons"));
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let open = gtk::Button::with_label("Open");
    open.add_css_class("suggested-action");
    let del = gtk::Button::with_label("Delete");
    del.add_css_class("destructive-action");
    let cancel = gtk::Button::with_label("Cancel");
    let flat = gtk::Button::with_label("More");
    flat.add_css_class("flat");
    let pillb = gtk::Button::with_label("Pill");
    pillb.add_css_class("pill");
    for b in [&open, &del, &cancel, &flat, &pillb] {
        buttons.append(b);
    }
    inspect_button(st, &open, "accent", "Click to edit Accent colors");
    inspect_button(st, &del, "destructive", "Click to edit Destructive colors");
    for b in [&cancel, &flat, &pillb] {
        inspect_button(st, b, "button", "Click to edit button shape (control radius)");
    }
    content.append(&buttons);

    content.append(&section("Status"));
    let pills = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    pills.append(&pill("Accent", "ac-accent"));
    pills.append(&pill("Success", "ac-success"));
    pills.append(&pill("Warning", "ac-warning"));
    pills.append(&pill("Error", "ac-error"));
    pills.append(&pill("Destructive", "ac-destructive"));
    for (i, (el, tip)) in [
        ("accent", "Click to edit Accent colors"),
        ("success", "Click to edit Success colors"),
        ("warning", "Click to edit Warning colors"),
        ("error", "Click to edit Error colors"),
        ("destructive", "Click to edit Destructive colors"),
    ].iter().enumerate() {
        if let Some(w) = pills.observe_children().item(i as u32).and_downcast::<gtk::Widget>() {
            inspect(st, &w, el, tip);
        }
    }
    content.append(&pills);
    let texts = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    for (t, c) in [("accent text", "accent"), ("success text", "success"), ("warning text", "warning"), ("error text", "error")] {
        let l = gtk::Label::new(Some(t));
        l.add_css_class(c);
        texts.append(&l);
    }
    for (i, (el, tip)) in [
        ("accent", "Click to edit Accent colors"),
        ("success", "Click to edit Success colors"),
        ("warning", "Click to edit Warning colors"),
        ("error", "Click to edit Error colors"),
    ].iter().enumerate() {
        if let Some(w) = texts.observe_children().item(i as u32).and_downcast::<gtk::Widget>() {
            inspect(st, &w, el, tip);
        }
    }
    content.append(&texts);

    let se = gtk::SearchEntry::new();
    se.set_placeholder_text(Some("Search files"));
    content.append(&se);
    inspect_capture(st, &se, "inputs", "Click to edit View colors");
    let inputs_heading = section("Inputs");
    inspect(st, &inputs_heading, "inputs", "Click to edit View colors");
    content.append(&inputs_heading);
    let inputs = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let sw = gtk::Switch::new();
    sw.set_active(true);
    sw.set_valign(gtk::Align::Center);
    let sc = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    sc.set_value(60.0);
    sc.set_hexpand(true);
    let cb = gtk::CheckButton::with_label("Show hidden");
    cb.set_active(true);
    inputs.append(&sw);
    inputs.append(&sc);
    inputs.append(&cb);
    inspect(st, &inputs, "inputs", "Click to edit View colors");
    content.append(&inputs);

    content.append(&section("Dialog and popover"));
    let dp = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let dlg = gtk::Box::new(gtk::Orientation::Vertical, 8);
    dlg.add_css_class("ac-dialog");
    dlg.set_hexpand(true);
    let dt = gtk::Label::new(Some("Rename Folder"));
    dt.add_css_class("heading");
    dlg.append(&dt);
    let de = gtk::Entry::new();
    de.set_text("Grok_Automation");
    dlg.append(&de);
    let db = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    db.set_homogeneous(true);
    let c2 = gtk::Button::with_label("Cancel");
    let rn = gtk::Button::with_label("Rename");
    rn.add_css_class("suggested-action");
    db.append(&c2);
    db.append(&rn);
    dlg.append(&db);
    let pop = gtk::Box::new(gtk::Orientation::Vertical, 2);
    pop.add_css_class("ac-popover");
    pop.set_valign(gtk::Align::Start);
    for t in ["Open With...", "Copy", "Properties"] {
        let b = gtk::Button::with_label(t);
        b.add_css_class("flat");
        pop.append(&b);
    }
    for b in [&c2, &rn] {
        inspect_button(st, b, "dialog", "Click to edit Dialog colors");
    }
    {
        let mut x = pop.first_child();
        while let Some(w) = x {
            if let Some(b) = w.downcast_ref::<gtk::Button>() {
                inspect_button(st, b, "popover", "Click to edit Popover colors");
            }
            x = w.next_sibling();
        }
    }
    inspect_capture(st, &de, "dialog", "Click to edit Dialog colors");
    inspect(st, &dlg, "dialog", "Click to edit Dialog colors");
    inspect(st, &pop, "popover", "Click to edit Popover colors");
    dp.append(&dlg);
    dp.append(&pop);
    content.append(&dp);

    content.append(&section("Long list (scrolls)"));
    let lb = gtk::ListBox::new();
    lb.add_css_class("boxed-list");
    lb.set_selection_mode(gtk::SelectionMode::None);
    for i in 1..=12 {
        lb.append(&prow(&format!("Recent file {i}"), "Modified today"));
    }
    inspect(st, &lb, "list", "Click to edit the scrollbar slider width");
    content.append(&lb);

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_child(Some(&content));
    scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    scroller.set_vscrollbar_policy(gtk::PolicyType::Always);
    scroller.set_overlay_scrolling(false);
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.add_css_class("ac-content");
    inspect(st, &scroller.vscrollbar(), "scrollbar", "Click to edit the scrollbar slider width");
    inspect(st, &content, "window", "Click to edit Window colors");
    body.append(&scroller);
    root.append(&body);
    let status = gtk::Label::new(Some("6 items, 1.2 TB free"));
    status.add_css_class("ac-statusbar");
    status.set_xalign(0.0);
    inspect(st, &status, "window", "Click to edit Window colors");
    root.append(&status);
    inspect(st, &root, "window", "Click to edit Window colors");
    outer.append(&root);
    outer.upcast()
}

// ---------- Window ----------

fn do_reset(st: &S) {
    let Some(win) = st.window() else { return };
    let d = adw::AlertDialog::new(
        Some("Reset Theme?"),
        Some("Remove the ammonite-chrome block from ~/.config/gtk-4.0/gtk.css and ~/.config/gtk-3.0/gtk.css (your own CSS outside the markers stays), or restore the newest backup. GNOME settings are not changed."),
    );
    d.add_responses(&[("cancel", "Cancel"), ("restore", "Restore Latest Backup"), ("clear", "Remove Theme Block")]);
    d.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    let st = st.clone();
    d.connect_response(None, move |_, resp| {
        let paths = apply::Paths::from_env();
        let notes = match resp {
            "clear" => apply::reset_all(&paths, false),
            "restore" => apply::reset_all(&paths, true),
            _ => return,
        };
        st.toast(&notes.join(" | "));
    });
    d.present(Some(&win));
}

pub fn build(app: &adw::Application, opts: &Options) {
    if let Some(w) = app.active_window() {
        w.present();
        return;
    }
    let provider = gtk::CssProvider::new();
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &provider, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
    let paths = apply::Paths::from_env();
    let mut cfg = apply::load_current(&paths).unwrap_or_default();
    gsettings::read_current(&mut cfg);
    let mut loaded_assets: Vec<(String, Vec<u8>)> = vec![];
    let mut load_msg: Option<String> = None;
    if let Some(path) = &opts.load {
        match crate::pack::load(path) {
            Ok(p) => {
                let n = p.asset_count();
                load_msg = Some(format!(
                    "Loaded {} {}{}",
                    path.display(),
                    if p.legacy_json { "(legacy JSON preset)" } else { "(.theme pack)" },
                    if n > 0 { format!(" with {n} bundled asset(s)") } else { String::new() }
                ));
                loaded_assets = p.assets;
                cfg = if p.legacy_json { p.theme.merged_onto(&cfg) } else { p.theme };
            }
            Err(e) => load_msg = Some(format!("Could not load theme: {e}")),
        }
    }
    if let Some(name) = &opts.preset {
        match presets::find(name) {
            Some(p) => cfg = p.merged_onto(&cfg),
            None => eprintln!("ammonite-chrome: unknown preset '{name}'"),
        }
    }
    let toasts = adw::ToastOverlay::new();
    let st: S = Rc::new(State {
        cfg: RefCell::new(cfg.clone()),
        syncing: Cell::new(false),
        syncers: RefCell::new(vec![]),
        listeners: RefCell::new(vec![]),
        provider,
        toasts: toasts.clone(),
        window: RefCell::new(None),
        assets: RefCell::new(vec![]),
        asset_note: RefCell::new(None),
        jumps: RefCell::new(std::collections::HashMap::new()),
        stack: RefCell::new(None),
    });
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Ammonite Chrome")
        .default_width(1440)
        .default_height(880)
        .build();
    *st.window.borrow_mut() = Some(window.clone());
    window.set_icon_name(Some("com.webaugur.AmmoniteChrome"));

    // The editor window follows the desktop's light/dark setting like every other app.
    // (It used to force its own color scheme from the edited config's GNOME color-scheme,
    // which pinned the window light/dark and ignored Display Mode toggles.) The Live
    // Preview keeps showing the edited palette through its own scoped .ac-preview CSS.
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::Default);

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_hexpand(true);
    stack.add_titled(&colors_page(&st), Some("colors"), "Colors");
    stack.add_titled(&chrome_page(&st), Some("chrome"), "Chrome");
    stack.add_titled(&gnome_page(&st), Some("gnome"), "GNOME");
    stack.add_titled(&mutter_page(&st), Some("mutter"), "Mutter");
    stack.add_titled(&presets_page(&st), Some("presets"), "Presets");
    stack.add_titled(&custom_css_page(&st), Some("custom"), "CSS");
    stack.add_titled(&generated_page(&st), Some("generated"), "Output");
    stack.add_titled(&legacy_page(&st), Some("legacy"), "Legacy");
    stack.add_titled(&crate::sounds::page({ let st = st.clone(); move |m: &str| st.toast(m) }), Some("sounds"), "Sounds");
    stack.add_titled(&crate::wallpaper::page(
        { let st = st.clone(); move |m: &str| st.toast(m) },
        { let st = st.clone(); move || st.assets.borrow().clone() },
        { let st = st.clone(); move || st.window() },
    ), Some("wallpaper"), "Wallpaper");
    stack.child_by_name("sounds").unwrap().set_tooltip_text(Some("Event sounds, spatial placement and mouse whoosh"));
    stack.child_by_name("chrome").unwrap().set_tooltip_text(Some("Chrome and Geometry"));
    stack.child_by_name("gnome").unwrap().set_tooltip_text(Some("GNOME 50 Appearance"));
    stack.child_by_name("custom").unwrap().set_tooltip_text(Some("Custom CSS"));
    stack.child_by_name("generated").unwrap().set_tooltip_text(Some("Generated CSS"));
    stack.child_by_name("legacy").unwrap().set_tooltip_text(Some("Legacy (GTK3 and older)"));
    let editor = stack.clone();
    *st.stack.borrow_mut() = Some(stack.clone());

    let pane = gtk::Paned::new(gtk::Orientation::Horizontal);
    pane.set_start_child(Some(&editor));
    pane.set_end_child(Some(&build_preview(&st)));
    pane.set_position(720);
    pane.set_resize_start_child(true);
    pane.set_resize_end_child(true);
    pane.set_shrink_start_child(false);
    pane.set_shrink_end_child(false);
    toasts.set_child(Some(&pane));

    let title = adw::WindowTitle::new("Ammonite Chrome", &cfg.name);
    {
        let title = title.clone();
        st.on_change(move |c| title.set_subtitle(&c.name));
    }
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    let apply_btn = gtk::Button::with_label("Apply");
    apply_btn.add_css_class("suggested-action");
    apply_btn.set_tooltip_text(Some("Back up, then write the managed block to ~/.config/gtk-4.0/gtk.css (and GNOME settings if enabled)"));
    {
        let st = st.clone();
        apply_btn.connect_clicked(move |_| {
            let cfg = st.cfg.borrow().clone();
            match apply::apply_all(&apply::Paths::from_env(), &cfg) {
                Ok(notes) => st.toast(&format!("{}. Restart GTK4 apps to see CSS changes.", notes.join(" | "))),
                Err(e) => st.toast(&e),
            }
        });
    }
    let reset_btn = gtk::Button::with_label("Reset...");
    {
        let st = st.clone();
        reset_btn.connect_clicked(move |_| do_reset(&st));
    }
    header.pack_end(&apply_btn);
    header.pack_start(&reset_btn);

    // Horizontal page tabs directly under the headerbar, full width above the editor + preview split.
    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_halign(gtk::Align::Center);
    switcher.add_css_class("ac-tabs");
    let tabs = gtk::ScrolledWindow::new();
    tabs.set_child(Some(&switcher));
    tabs.set_hscrollbar_policy(gtk::PolicyType::Automatic);
    tabs.set_vscrollbar_policy(gtk::PolicyType::Never);
    tabs.set_propagate_natural_height(true);
    tabs.set_propagate_natural_width(false);
    tabs.add_css_class("toolbar");
    let tabs_bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tabs_bar.add_css_class("ac-tabsbar");
    tabs_bar.append(&tabs);
    tabs_bar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let tabs_css = gtk::CssProvider::new();
    tabs_css.load_from_string(".ac-tabsbar { background-color: var(--headerbar-bg-color); } .ac-tabs { padding: 4px 8px; } .ac-tabs > button { padding-left: 14px; padding-right: 14px; }");
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &tabs_css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }

    let jump_css = gtk::CssProvider::new();
    jump_css.load_from_string(
        ".jump-highlight { outline: 2px solid var(--accent-bg-color); outline-offset: -2px; border-radius: 9px; \
         background-image: linear-gradient(alpha(var(--accent-color), 0.22), alpha(var(--accent-color), 0.22)); \
         transition: all 250ms ease-out; }",
    );
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &jump_css, gtk::STYLE_PROVIDER_PRIORITY_USER + 2);
    }

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.add_top_bar(&tabs_bar);
    tv.set_content(Some(&toasts));
    window.set_content(Some(&tv));
    if let Some(p) = &opts.page {
        if let Some(name) = resolve_page(p) {
            stack.set_visible_child_name(name);
        } else {
            eprintln!("ammonite-chrome: unknown page '{p}'");
        }
    }
    *st.assets.borrow_mut() = loaded_assets;
    st.load(cfg);
    if let Some(m) = load_msg {
        st.toast(&m);
    }
    window.present();
}


/// Map a --page value (short tab name or original page name) to the stack page name.
pub fn resolve_page(name: &str) -> Option<&'static str> {
    let n: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    Some(match n.as_str() {
        "colors" | "colour" | "colours" => "colors",
        "chrome" | "chromeandgeometry" | "geometry" => "chrome",
        "gnome" | "gnome50" | "gnome50appearance" | "appearance" => "gnome",
        "presets" | "preset" => "presets",
        "css" | "custom" | "customcss" => "custom",
        "output" | "generated" | "generatedcss" => "generated",
        "legacy" | "legacygtk3" | "gtk3" => "legacy",
        "mutter" => "mutter",
        "sounds" | "sound" | "audio" => "sounds",
        "wallpaper" | "wallpapers" | "background" | "clan" | "clans" => "wallpaper",
        _ => return None,
    })
}

#[cfg(test)]
mod page_tests {
    use super::resolve_page;
    #[test]
    fn page_aliases() {
        assert_eq!(resolve_page("Chrome and Geometry"), Some("chrome"));
        assert_eq!(resolve_page("GNOME 50 Appearance"), Some("gnome"));
        assert_eq!(resolve_page("custom"), Some("custom"));
        assert_eq!(resolve_page("CSS"), Some("custom"));
        assert_eq!(resolve_page("Output"), Some("generated"));
        assert_eq!(resolve_page("Generated CSS"), Some("generated"));
        assert_eq!(resolve_page("Legacy (GTK3)"), Some("legacy"));
        assert_eq!(resolve_page("legacy"), Some("legacy"));
        assert_eq!(resolve_page("nope"), None);
    }
}

// ---------- Click-to-inspect: jump from the Live Preview to the matching setting ----------

/// Preview element -> setting target key.
pub const JUMP_MAP: &[(&str, &str)] = &[
    ("window-controls", "gnome:button_layout"),
    ("headerbar", "color:headerbar_bg_color"),
    ("sidebar", "color:sidebar_bg_color"),
    ("card", "color:card_bg_color"),
    ("thumbnail", "color:thumbnail_bg_color"),
    ("accent", "color:accent_bg_color"),
    ("destructive", "color:destructive_bg_color"),
    ("success", "color:success_bg_color"),
    ("warning", "color:warning_bg_color"),
    ("error", "color:error_bg_color"),
    ("button", "chrome:control_radius"),
    ("inputs", "color:view_bg_color"),
    ("dialog", "color:dialog_bg_color"),
    ("popover", "color:popover_bg_color"),
    ("list", "chrome:scrollbar_width"),
    ("scrollbar", "chrome:scrollbar_width"),
    ("window", "color:window_bg_color"),
];

pub fn jump_target(element: &str) -> Option<&'static str> {
    JUMP_MAP.iter().find(|(e, _)| *e == element).map(|(_, t)| *t)
}

impl State {
    fn reg(&self, key: &str, page: &str, w: &impl IsA<gtk::Widget>) {
        self.jumps.borrow_mut().insert(key.to_string(), (page.to_string(), w.clone().upcast()));
    }

    /// Switch to the target's tab, scroll it into view and flash a highlight.
    fn jump(&self, key: &str) {
        let Some((page, widget)) = self.jumps.borrow().get(key).cloned() else {
            eprintln!("ammonite-chrome: no setting registered for {key}");
            return;
        };
        if let Some(stack) = self.stack.borrow().as_ref() {
            stack.set_visible_child_name(&page);
        }
        glib::idle_add_local_once(move || {
            let mut anc = widget.parent();
            while let Some(a) = anc {
                if let Some(sw) = a.downcast_ref::<gtk::ScrolledWindow>() {
                    if let Some(child) = sw.child() {
                        if let Some(b) = widget.compute_bounds(&child) {
                            let adj = sw.vadjustment();
                            let center = b.y() as f64 + b.height() as f64 / 2.0;
                            let v = (center - adj.page_size() / 2.0).clamp(adj.lower(), (adj.upper() - adj.page_size()).max(adj.lower()));
                            adj.set_value(v);
                        }
                    }
                    break;
                }
                anc = a.parent();
            }
            widget.add_css_class("jump-highlight");
            let w2 = widget.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                w2.remove_css_class("jump-highlight");
            });
        });
    }
}

/// Make a preview widget clickable: pointer cursor, tooltip, and a click that jumps to the
/// setting for the given preview element. The click is claimed so the outer window fallback
/// does not also fire.
fn inspect(st: &S, w: &impl IsA<gtk::Widget>, element: &str, tip: &str) {
    let Some(key) = jump_target(element) else { return };
    let w = w.as_ref();
    w.set_cursor_from_name(Some("pointer"));
    w.set_tooltip_text(Some(tip));
    let g = gtk::GestureClick::new();
    g.set_button(gdk::BUTTON_PRIMARY);
    let st = st.clone();
    g.connect_released(move |g, _n, _x, _y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        st.jump(key);
    });
    w.add_controller(g);
}

/// Same for mock GtkButtons (they consume clicks themselves, so use their clicked signal).
/// Capture-phase variant for editable entries, which consume clicks before bubble-phase gestures.
fn inspect_capture(st: &S, w: &impl IsA<gtk::Widget>, element: &str, tip: &str) {
    let Some(key) = jump_target(element) else { return };
    let w = w.as_ref();
    w.set_tooltip_text(Some(tip));
    let g = gtk::GestureClick::new();
    g.set_button(gdk::BUTTON_PRIMARY);
    g.set_propagation_phase(gtk::PropagationPhase::Capture);
    let st = st.clone();
    // Entries keep the release, so jump on press.
    g.connect_pressed(move |_, _n, _x, _y| st.jump(key));
    w.add_controller(g);
}

fn inspect_button(st: &S, b: &gtk::Button, element: &str, tip: &str) {
    let Some(key) = jump_target(element) else { return };
    b.set_tooltip_text(Some(tip));
    b.set_cursor_from_name(Some("pointer"));
    let st = st.clone();
    b.connect_clicked(move |_| st.jump(key));
}

#[cfg(test)]
mod jump_tests {
    use super::jump_target;
    #[test]
    fn preview_elements_map_to_settings() {
        assert_eq!(jump_target("window-controls"), Some("gnome:button_layout"));
        assert_eq!(jump_target("headerbar"), Some("color:headerbar_bg_color"));
        assert_eq!(jump_target("sidebar"), Some("color:sidebar_bg_color"));
        assert_eq!(jump_target("card"), Some("color:card_bg_color"));
        assert_eq!(jump_target("button"), Some("chrome:control_radius"));
        assert_eq!(jump_target("scrollbar"), Some("chrome:scrollbar_width"));
        assert_eq!(jump_target("window"), Some("color:window_bg_color"));
        assert_eq!(jump_target("nope"), None);
    }
}

