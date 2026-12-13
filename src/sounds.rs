//! Sounds tab: event sound theme, triangle spatial placement (FL top-left,
//! FR top-right, FC bottom-center), L/R and U/D inversion, mouse air whoosh,
//! and test buttons. Settings are live (com.webaugur.ammonite.sounds) and are
//! not part of the theme Apply flow. Playback is done by ammonite-soundd.
use adw::prelude::*;
use gtk::{gio, glib};
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::rc::Rc;

pub const SCHEMA: &str = "com.webaugur.ammonite.sounds";
pub const EXT_UUID: &str = "ammonite-sounds@webaugur.com";
/// (gsettings id, label, freedesktop sound theme directory)
pub const THEMES: &[(&str, &str, &str)] = &[
    ("cherokee", "Cherokee", "ammonite-cherokee"),
    ("platinum", "Platinum", "ammonite-platinum"),
    ("yaru", "Yaru", "Yaru"),
    ("freedesktop", "Freedesktop", "freedesktop"),
];

type Toast = Rc<dyn Fn(&str)>;

pub fn socket_path() -> PathBuf {
    glib::user_runtime_dir().join("ammonite-soundd.sock")
}

pub fn send(msg: &str) -> std::io::Result<()> {
    let s = UnixDatagram::unbound()?;
    s.send_to(msg.as_bytes(), socket_path()).map(|_| ())
}

fn start_daemon() {
    let _ = std::process::Command::new("systemctl").args(["--user", "start", "--no-block", "ammonite-soundd.service"]).status();
}

fn test(toast: &Toast, msg: &str) {
    if send(msg).is_err() {
        start_daemon();
        toast("Starting the sound daemon (ammonite-soundd). Press the button again.");
    }
}

pub fn theme_index(id: &str) -> u32 {
    THEMES.iter().position(|t| t.0 == id).unwrap_or(0) as u32
}

fn group(title: &str, desc: &str) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title(title).build();
    if !desc.is_empty() {
        g.set_description(Some(desc));
    }
    g
}

fn switch(s: &gio::Settings, key: &str, title: &str, subtitle: &str) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(title).subtitle(subtitle).build();
    s.bind(key, &r, "active").build();
    r
}

fn slider(s: &gio::Settings, key: &str, title: &str, subtitle: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).subtitle(subtitle).build();
    let sc = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.05);
    sc.set_width_request(240);
    sc.set_valign(gtk::Align::Center);
    sc.set_draw_value(false);
    s.bind(key, &sc.adjustment(), "value").build();
    r.add_suffix(&sc);
    r
}

fn buttons(toast: &Toast, title: &str, subtitle: &str, items: &[(&str, &str)]) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).subtitle(subtitle).build();
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    b.set_valign(gtk::Align::Center);
    for (label, msg) in items {
        let btn = gtk::Button::with_label(label);
        let t = toast.clone();
        let m = msg.to_string();
        btn.connect_clicked(move |_| test(&t, &m));
        b.append(&btn);
    }
    r.add_suffix(&b);
    r
}

/// Point GNOME's own system sounds (bell, USB, volume, screenshot) at the theme.
/// With GNOME Settings' "__custom" alert-sound theme, only its Inherits= line
/// changes, so a custom alert sound is kept.
pub fn sync_system_theme(dir: &str) -> Result<String, String> {
    let snd = crate::gsettings::settings_for("org.gnome.desktop.sound").ok_or("org.gnome.desktop.sound is not installed")?.0;
    if snd.string("theme-name").as_str() == "__custom" {
        let p = glib::user_data_dir().join("sounds/__custom/index.theme");
        let txt = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut found = false;
        let lines: Vec<String> = txt
            .lines()
            .map(|l| {
                if l.starts_with("Inherits=") {
                    found = true;
                    format!("Inherits={dir}")
                } else {
                    l.to_string()
                }
            })
            .collect();
        let mut out = lines.join("\n");
        if !found {
            out = out.replacen("[Sound Theme]", &format!("[Sound Theme]\nInherits={dir}"), 1);
        }
        out.push('\n');
        std::fs::write(&p, out).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(format!("System sounds now use {dir} (your custom alert sound is kept)"))
    } else {
        snd.set_string("theme-name", dir).map_err(|e| e.to_string())?;
        Ok(format!("System sound theme set to {dir}"))
    }
}

fn extension_on(sh: &gio::Settings) -> bool {
    sh.strv("enabled-extensions").iter().any(|u| u.as_str() == EXT_UUID)
}

pub fn page(toast: impl Fn(&str) + 'static) -> gtk::Widget {
    let toast: Toast = Rc::new(toast);
    let page = adw::PreferencesPage::new();
    let have = gio::SettingsSchemaSource::default().and_then(|src| src.lookup(SCHEMA, true)).is_some();
    if !have {
        page.add(&group("Sounds", "The com.webaugur.ammonite.sounds settings schema is not installed. Install the ammonite-chrome package to use event sounds."));
        return page.upcast();
    }
    let s = gio::Settings::new(SCHEMA);

    let g = group("Event Sounds", "Sounds for window, workspace and overview events, played by ammonite-soundd. Changes apply immediately.");
    g.add(&switch(&s, "enabled", "Event Sounds", "Master switch for all Ammonite event sounds and the mouse whoosh"));
    g.add(&slider(&s, "volume", "Volume", "Master volume for event sounds and the whoosh"));
    let combo = adw::ComboRow::builder().title("Sound Theme").subtitle("Cherokee (default) and Platinum include window sounds; Yaru and Freedesktop only have alerts").build();
    let labels: Vec<&str> = THEMES.iter().map(|t| t.1).collect();
    combo.set_model(Some(&gtk::StringList::new(&labels)));
    combo.set_selected(theme_index(s.string("theme").as_str()));
    {
        let s = s.clone();
        let toast = toast.clone();
        combo.connect_selected_notify(move |c| {
            let (id, _, dir) = THEMES[(c.selected() as usize).min(THEMES.len() - 1)];
            if s.string("theme").as_str() != id {
                let _ = s.set_string("theme", id);
                if s.boolean("sync-system-theme") {
                    match sync_system_theme(dir) {
                        Ok(m) => toast(&m),
                        Err(e) => toast(&e),
                    }
                }
            }
        });
    }
    {
        let combo = combo.clone();
        s.connect_changed(Some("theme"), move |s, _| {
            let i = theme_index(s.string("theme").as_str());
            if combo.selected() != i {
                combo.set_selected(i);
            }
        });
    }
    g.add(&combo);
    g.add(&switch(&s, "sync-system-theme", "Use for System Sounds", "Also use this theme for GNOME's bell, USB, volume and screenshot sounds"));
    page.add(&g);

    let g = group("Spatial Placement", "Sounds sit on a triangle across the screen: Left speaker top-left, Right speaker top-right, Center speaker bottom-center. Stereo systems still hear the vertical axis as tone and timing.");
    g.add(&switch(&s, "spatial-panning", "Spatial Placement", "Place sounds where the window or pointer is"));
    g.add(&switch(&s, "invert-lr", "Invert Left / Right", "Swap the left and right speakers"));
    g.add(&switch(&s, "invert-ud", "Invert Up / Down", "Put the center speaker at the top and left/right at the bottom"));
    g.add(&buttons(&toast, "Test Placement", "Plays a window-open sound at each spot (follows the invert switches)", &[
        ("Left", "play window-new -1 0"),
        ("Right", "play window-new 1 0"),
        ("Top", "play window-new 0 0"),
        ("Bottom", "play window-new 0 1"),
        ("Center", "play window-new 0 0.5"),
    ]));
    page.add(&g);

    let g = group("Motion Sound", "A sound that follows pointer speed and position. Silent when the pointer is still.");
    g.add(&switch(&s, "mouse-whoosh-enabled", "Motion Sound", "Plays as you sweep the pointer across the screen"));
    const STYLES: [(&str, &str); 3] = [("birds", "Birds"), ("harmonic", "Harmonic"), ("wind", "Wind")];
    let sc = adw::ComboRow::builder().title("Style").subtitle("Birds: songbirds gently talking. Harmonic: silky singing-bowl tone. Wind: soft moving air").build();
    let sl: Vec<&str> = STYLES.iter().map(|t| t.1).collect();
    sc.set_model(Some(&gtk::StringList::new(&sl)));
    let idx = |v: &str| STYLES.iter().position(|t| t.0 == v).unwrap_or(0) as u32;
    sc.set_selected(idx(s.string("mouse-sound-style").as_str()));
    {
        let s = s.clone();
        sc.connect_selected_notify(move |c| {
            let id = STYLES[(c.selected() as usize).min(STYLES.len() - 1)].0;
            if s.string("mouse-sound-style").as_str() != id {
                let _ = s.set_string("mouse-sound-style", id);
            }
        });
    }
    {
        let sc = sc.clone();
        s.connect_changed(Some("mouse-sound-style"), move |s, _| {
            let i = idx(s.string("mouse-sound-style").as_str());
            if sc.selected() != i {
                sc.set_selected(i);
            }
        });
    }
    g.add(&sc);
    g.add(&slider(&s, "mouse-whoosh-intensity", "Intensity", "How loud the motion sound gets at speed"));
    g.add(&slider(&s, "mouse-whoosh-tone", "Tone", "Warm and low on the left, bright and high on the right"));
    page.add(&g);

    let g = group("Events", "");
    for (key, title, sub) in [
        ("window-open", "Window Open", "A window appears"),
        ("window-close", "Window Close", "A window closes"),
        ("window-minimize", "Minimize / Restore", "A window is minimized or restored"),
        ("window-maximize", "Maximize / Unmaximize", "A window is maximized or restored to its size"),
        ("window-focus", "Focus / Click", "Very quiet tap when another window gets focus"),
        ("workspace-switch", "Workspace Switch", "Switching workspaces"),
        ("overview", "Overview", "Opening and closing the Activities overview"),
    ] {
        g.add(&switch(&s, key, title, sub));
    }
    page.add(&g);

    let g = group("Preview", "Audition the selected theme.");
    g.add(&buttons(&toast, "Alerts", "", &[("Alert", "play bell 0 0.5"), ("Error", "play dialog-error 0 0.5"), ("Trash", "play trash-empty 0 0.5"), ("Complete", "play complete 0 0.5")]));
    g.add(&buttons(&toast, "Windows", "", &[
        ("Open", "play window-new 0 0.5"),
        ("Close", "play window-close 0 0.5"),
        ("Minimize", "play window-minimized 0 0.5"),
        ("Maximize", "play window-maximized 0 0.5"),
        ("Focus", "play window-switch 0 0.5"),
    ]));
    page.add(&g);

    if let Some((sh, _)) = crate::gsettings::settings_for("org.gnome.shell") {
        let g = group("GNOME Shell", "");
        let row = adw::ActionRow::builder().title("Ammonite Sounds extension").build();
        let btn = gtk::Button::with_label("Enable");
        btn.set_valign(gtk::Align::Center);
        let refresh = {
            let row = row.clone();
            let btn = btn.clone();
            move |sh: &gio::Settings| {
                let on = extension_on(sh);
                row.set_subtitle(if on { "Enabled: window and pointer events are sent to ammonite-soundd" } else { "Off: only the Preview buttons make sound" });
                btn.set_visible(!on);
            }
        };
        refresh(&sh);
        {
            let toast = toast.clone();
            btn.connect_clicked(move |_| {
                let Some((sh, _)) = crate::gsettings::settings_for("org.gnome.shell") else { return };
                let mut v: Vec<String> = sh.strv("enabled-extensions").iter().map(|u| u.to_string()).collect();
                if !v.iter().any(|u| u == EXT_UUID) {
                    v.push(EXT_UUID.to_string());
                }
                let refs: Vec<&str> = v.iter().map(|x| x.as_str()).collect();
                match sh.set_strv("enabled-extensions", refs.as_slice()) {
                    Ok(_) => toast("Ammonite Sounds enabled. If it was just installed, it starts at your next login."),
                    Err(e) => toast(&e.to_string()),
                }
            });
        }
        sh.connect_changed(Some("enabled-extensions"), move |sh, _| refresh(sh));
        row.add_suffix(&btn);
        g.add(&row);
        page.add(&g);
        // keep the settings object alive with the page
        unsafe { page.set_data("ac-shell-settings", sh) };
    }
    unsafe { page.set_data("ac-sound-settings", s) };
    page.upcast()
}
