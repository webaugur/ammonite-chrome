//! Wallpaper page: Seven Clans chooser (wallpaper light/dark, icon theme,
//! GTK palette, Ptyxis palette), a thumbnail grid of installed and bundled
//! wallpapers, and "Add/Load custom wallpaper...". Changes apply immediately
//! and are not part of the theme Apply flow. No list is rebuilt on click, so
//! nothing scrolls or moves by itself.
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Toast = Rc<dyn Fn(&str)>;
type Assets = Rc<dyn Fn() -> Vec<(String, Vec<u8>)>>;

/// (id, English name, icon theme directory suffix)
pub const CLANS: &[(&str, &str, &str)] = &[
    ("wolf", "Wolf", "Wolf"),
    ("paint", "Paint", "Paint"),
    ("deer", "Deer", "Deer"),
    ("bird", "Bird", "Bird"),
    ("longhair", "Long Hair", "LongHair"),
    ("blue", "Blue", "Blue"),
    ("wildpotato", "Wild Potato", "WildPotato"),
];

const EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg"];
const CLAN_BEGIN: &str = "/* BEGIN ammonite-clan */";
const CLAN_END: &str = "/* END ammonite-clan */";
const CSS: &str = ".wp-thumb { padding: 3px; border-radius: 8px; border: 3px solid transparent; background: none; }
.wp-current { border-color: @accent_bg_color; }
.wp-thumb picture { border-radius: 5px; }";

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

/// Where a clan file lives: installed system copy first, then the copy shipped
/// with ammonite-chrome, then the Live ISO source tree.
fn clan_file(rel: &str, installed: &[&str]) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = installed.iter().map(PathBuf::from).collect();
    cands.push(PathBuf::from("/usr/share/ammonite-chrome/clans").join(rel));
    cands.push(glib::home_dir().join("Documents/Grok_Automation/ammonite-live/assets/cherokee-themes").join(rel));
    cands.into_iter().find(|p| p.is_file())
}

fn clan_wallpaper(id: &str, dark: bool) -> Option<PathBuf> {
    let name = format!("{id}-{}.jpg", if dark { "dark" } else { "light" });
    clan_file(&format!("wallpapers/{name}"), &[&format!("/usr/share/backgrounds/ammonite-cherokee/{name}")])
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

fn is_dark() -> bool {
    gio::Settings::new("org.gnome.desktop.interface").string("color-scheme") == "prefer-dark"
}

fn clan_block_bounds(s: &str) -> Option<(usize, usize)> {
    let a = s.find(CLAN_BEGIN)?;
    let e = s[a..].find(CLAN_END)? + a + CLAN_END.len();
    let e = if s[e..].starts_with('\n') { e + 1 } else { e };
    Some((a, e))
}

/// Put the clan GTK palette in its own marked block at the top of gtk.css
/// (before ammonite-chrome's managed block, which is left untouched).
fn write_clan_css(css: &str) -> std::io::Result<()> {
    let dir = glib::user_config_dir().join("gtk-4.0");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join("gtk.css");
    let existing = std::fs::read_to_string(&target).unwrap_or_default();
    let rest = match clan_block_bounds(&existing) {
        Some((a, e)) => format!("{}{}", &existing[..a], &existing[e..]),
        None => existing,
    };
    let body = css.trim_end();
    std::fs::write(&target, format!("{CLAN_BEGIN}\n{body}\n{CLAN_END}\n{rest}"))
}

fn ptyxis_palette_name(id: &str) -> String {
    let name = CLANS.iter().find(|c| c.0 == id).map(|c| c.1).unwrap_or(id);
    format!("Cherokee {name} Clan")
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

/// Active clan: from the Ptyxis palette if it names a clan, else from the wallpaper file name.
pub fn current_clan() -> Option<&'static str> {
    if let Some(p) = current_ptyxis_palette() {
        for (id, name, _) in CLANS {
            if p == format!("Cherokee {name} Clan") {
                return Some(id);
            }
        }
    }
    let (l, d) = current_paths();
    for p in [d, l].into_iter().flatten() {
        let f = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        for (id, _, _) in CLANS {
            if f == format!("{id}-light.jpg") || f == format!("{id}-dark.jpg") {
                return Some(id);
            }
        }
    }
    None
}

/// Apply a clan. Returns a short summary of what was set.
pub fn apply_clan(id: &str) -> Result<String, String> {
    let (_, name, icon_suffix) = *CLANS.iter().find(|c| c.0 == id).ok_or("unknown clan")?;
    let mut done: Vec<String> = vec![];
    let mut skipped: Vec<String> = vec![];

    match (clan_wallpaper(id, false), clan_wallpaper(id, true)) {
        (Some(l), Some(d)) => {
            set_background(&l, &d)?;
            done.push("wallpaper".into());
        }
        _ => return Err(format!("Wallpapers for the {name} Clan were not found")),
    }

    // Icon theme: use it if installed, otherwise install the shipped copy for this user.
    let icon = format!("Ammonite-Cherokee-{icon_suffix}");
    let sys = PathBuf::from("/usr/share/icons").join(&icon);
    let usr = home_data().join("icons").join(&icon);
    let have_icon = if sys.join("index.theme").is_file() || usr.join("index.theme").is_file() {
        true
    } else if let Some(src) = clan_file(&format!("icons/{icon}/index.theme"), &[]) {
        copy_dir(src.parent().unwrap(), &usr).is_ok()
            && clan_file("icons/Ammonite-Cherokee/index.theme", &["/usr/share/icons/Ammonite-Cherokee/index.theme"])
                .map(|base| {
                    let bdst = home_data().join("icons/Ammonite-Cherokee");
                    Path::new("/usr/share/icons/Ammonite-Cherokee/index.theme").is_file()
                        || bdst.join("index.theme").is_file()
                        || copy_dir(base.parent().unwrap(), &bdst).is_ok()
                })
                .unwrap_or(true)
    } else {
        false
    };
    if have_icon {
        gio::Settings::new("org.gnome.desktop.interface").set_string("icon-theme", &icon).map_err(|e| e.to_string())?;
        done.push("icons".into());
    } else {
        skipped.push("icons".into());
    }

    // GTK palette (libadwaita named colors), light or dark to match the color scheme.
    let variant = if is_dark() { "dark" } else { "light" };
    match clan_file(&format!("palette/gtk/{id}-{variant}.css"), &[&format!("/usr/share/ammonite-cherokee/palette/gtk/{id}-{variant}.css")]) {
        Some(p) => match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|c| write_clan_css(&c).map_err(|e| e.to_string())) {
            Ok(()) => done.push("GTK palette".into()),
            Err(e) => return Err(format!("Could not write GTK palette: {e}")),
        },
        None => skipped.push("GTK palette".into()),
    }

    // Ptyxis palette: make sure the .palette file is in the user's palette folder.
    let pal_dir = home_data().join("org.gnome.Ptyxis/palettes");
    let pal_name = format!("Cherokee-{id}.palette");
    let pal_ok = pal_dir.join(&pal_name).is_file()
        || clan_file(&format!("palette/ptyxis/{pal_name}"), &[&format!("/etc/skel/.local/share/org.gnome.Ptyxis/palettes/{pal_name}")])
            .map(|src| std::fs::create_dir_all(&pal_dir).and_then(|_| std::fs::copy(&src, pal_dir.join(&pal_name))).is_ok())
            .unwrap_or(false);
    if pal_ok && set_ptyxis_palette(&ptyxis_palette_name(id)) {
        done.push("Ptyxis palette".into());
    } else {
        skipped.push("Ptyxis palette".into());
    }
    gio::Settings::sync();

    let mut msg = format!("{name} Clan applied: {}", done.join(", "));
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
    flow: gtk::FlowBox,
    items: RefCell<Vec<Item>>,
    clan_status: gtk::Label,
    clan_buttons: Vec<(&'static str, gtk::ToggleButton)>,
}

impl Page {
    fn refresh_marks(&self) {
        let (l, d) = current_paths();
        for it in self.items.borrow().iter() {
            let p = match &it.src {
                Src::File(p) => p.clone(),
                Src::Bundled(n, _) => user_bg_dir().join("ammonite").join(Path::new(n).file_name().unwrap_or_default()),
            };
            let cur = l.as_deref().map(|x| same(x, &p)).unwrap_or(false) || d.as_deref().map(|x| same(x, &p)).unwrap_or(false);
            if cur {
                it.button.add_css_class("wp-current");
            } else {
                it.button.remove_css_class("wp-current");
            }
        }
        let active = current_clan();
        for (id, b) in &self.clan_buttons {
            if active == Some(*id) {
                b.add_css_class("suggested-action");
            } else {
                b.remove_css_class("suggested-action");
            }
        }
        self.clan_status.set_text(&match active {
            Some(id) => format!("Current clan: {} Clan", CLANS.iter().find(|c| c.0 == id).map(|c| c.1).unwrap_or(id)),
            None => "Current clan: none (wallpaper and Ptyxis palette do not match a clan)".to_string(),
        });
    }

    fn add_item(self: &Rc<Self>, src: Src, label: String, thumb: &Path) {
        let pic = gtk::Picture::for_filename(thumb);
        pic.set_content_fit(gtk::ContentFit::Cover);
        pic.set_can_shrink(true);
        pic.set_size_request(176, 99);
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 4);
        bx.append(&pic);
        let l = gtk::Label::new(Some(&label));
        l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        l.set_max_width_chars(20);
        l.add_css_class("caption");
        bx.append(&l);
        let b = gtk::Button::builder().child(&bx).tooltip_text(&label).build();
        b.add_css_class("wp-thumb");
        let idx = self.items.borrow().len();
        let me = self.clone();
        b.connect_clicked(move |_| me.apply_item(idx));
        self.flow.insert(&b, -1);
        self.items.borrow_mut().push(Item { src, label, button: b });
    }

    fn apply_item(&self, idx: usize) {
        let items = self.items.borrow();
        let Some(it) = items.get(idx) else { return };
        let path = match &it.src {
            Src::File(p) => p.clone(),
            Src::Bundled(n, data) => {
                let dir = user_bg_dir().join("ammonite");
                let dst = dir.join(Path::new(n).file_name().unwrap_or_default());
                if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&dst, data)) {
                    (self.toast)(&format!("Could not save bundled wallpaper: {e}"));
                    return;
                }
                dst
            }
        };
        drop(items);
        match set_background(&path, &path) {
            Ok(()) => (self.toast)(&format!("Wallpaper: {}", it_label(&path))),
            Err(e) => (self.toast)(&format!("Could not set wallpaper: {e}")),
        }
        self.refresh_marks();
    }

    fn populate(self: &Rc<Self>) {
        // Remove old children, then rebuild (only on page build or after adding a custom file).
        while let Some(c) = self.flow.first_child() {
            self.flow.remove(&c);
        }
        self.items.borrow_mut().clear();
        let mut files = vec![];
        scan(Path::new("/usr/share/backgrounds"), 3, &mut files);
        scan(&user_bg_dir(), 3, &mut files);
        // Seven Clans wallpapers shipped with ammonite-chrome, if not installed system-wide.
        if !Path::new("/usr/share/backgrounds/ammonite-cherokee").is_dir() {
            if let Some(w) = clan_wallpaper("wolf", false) {
                scan(w.parent().unwrap(), 0, &mut files);
            }
        }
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
            let label = format!("{} (theme)", Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
            // Thumbnail from a temp copy in the user cache.
            let tmp = glib::user_cache_dir().join("ammonite-chrome/theme-wallpapers").join(Path::new(&name).file_name().unwrap_or_default());
            let _ = std::fs::create_dir_all(tmp.parent().unwrap()).and_then(|_| std::fs::write(&tmp, &data));
            self.add_item(Src::Bundled(name, data), label, &tmp);
        }
        self.refresh_marks();
    }
}

fn it_label(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn group(title: &str, desc: &str) -> adw::PreferencesGroup {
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

    // --- Seven Clans ---
    let clan_status = gtk::Label::new(None);
    clan_status.set_xalign(0.0);
    let cg = group("Cherokee Seven Clans", "Pick a clan and press Apply Clan: sets the clan's light and dark wallpapers, icon theme, GTK palette and Ptyxis palette.");
    let cbox = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_max_children_per_line(7);
    flow.set_min_children_per_line(2);
    flow.set_column_spacing(6);
    flow.set_row_spacing(6);
    flow.set_homogeneous(true);
    let mut clan_buttons = vec![];
    let preselect = current_clan().unwrap_or("wildpotato");
    let mut leader: Option<gtk::ToggleButton> = None;
    for (id, name, _) in CLANS {
        let tb = gtk::ToggleButton::with_label(&format!("{name} Clan"));
        if let Some(l) = &leader {
            tb.set_group(Some(l));
        } else {
            leader = Some(tb.clone());
        }
        tb.set_active(*id == preselect);
        if let Some(w) = clan_wallpaper(id, is_dark()) {
            tb.set_tooltip_text(Some(&w.to_string_lossy()));
        }
        flow.insert(&tb, -1);
        clan_buttons.push((*id, tb));
    }
    cbox.append(&flow);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    clan_status.set_hexpand(true);
    row.append(&clan_status);
    let apply = gtk::Button::with_label("Apply Clan");
    apply.add_css_class("suggested-action");
    row.append(&apply);
    cbox.append(&row);
    cg.add(&cbox);
    page.add(&cg);

    // --- Wallpapers ---
    let wg = group("Wallpapers", "Click a wallpaper to use it for both light and dark style. The current one is outlined.");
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
        flow: wflow,
        items: RefCell::new(vec![]),
        clan_status,
        clan_buttons,
    });
    st.populate();

    {
        let st = st.clone();
        apply.connect_clicked(move |_| {
            let Some((id, _)) = st.clan_buttons.iter().find(|(_, b)| b.is_active()) else { return };
            match apply_clan(id) {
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
