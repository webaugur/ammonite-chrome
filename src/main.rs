mod apply;
mod css;
mod gsettings;
mod model;
mod pack;
mod presets;
mod ui;
mod sounds;
mod wallpaper;

use adw::prelude::*;
use gtk::glib::ExitCode;
use model::ThemeConfig;

const USAGE: &str = "ammonite-chrome - theme editor for GNOME 50 / GTK4 / Libadwaita

Usage: ammonite-chrome [OPTIONS] [FILE.theme]

GUI options:
  FILE.theme | --load FILE   open with a .theme pack (or legacy JSON preset) loaded
  --preset NAME          start with a built-in preset loaded (not applied)
  --page NAME            open a page: colors, chrome, gnome, presets, css|custom, output|generated, legacy, sounds, wallpaper

Command-line tools:
  --list-presets         list built-in presets
  --print-css [NAME]     print the GTK4 managed block (current config, or preset NAME)
  --print-gtk3-css [NAME]  print the legacy GTK3 managed block
  --apply-preset NAME    headless Apply of a preset (backs up gtk.css first)
  --apply-theme FILE     headless Apply of a .theme pack (backs up gtk.css first)
  --css-only             with --apply-preset/--apply-theme: do not touch gsettings
  --export-theme FILE [--preset NAME]
                         write a .theme pack of the named preset or current settings
  --reset                remove the ammonite-chrome block from gtk-4.0/gtk-3.0 gtk.css
  --restore-backup       restore the newest gtk.css backups
  -h, --help, --version
";

fn preset_or_exit(name: &str) -> Result<ThemeConfig, ExitCode> {
    presets::find(name).ok_or_else(|| {
        eprintln!("ammonite-chrome: unknown preset '{name}' (try --list-presets)");
        ExitCode::FAILURE
    })
}

fn current_config() -> ThemeConfig {
    let paths = apply::Paths::from_env();
    apply::load_current(&paths).unwrap_or_default()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut opts = ui::Options::default();
    let mut apply_preset: Option<String> = None;
    let mut css_only = false;
    let mut apply_theme: Option<String> = None;
    let mut export_theme: Option<String> = None;
    let mut export_preset: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" => {
                println!("ammonite-chrome {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--list-presets" => {
                for p in presets::builtin() {
                    println!("{}", p.name);
                }
                return ExitCode::SUCCESS;
            }
            a @ ("--print-css" | "--print-gtk3-css") => {
                let cfg = match args.get(i + 1) {
                    Some(n) => match preset_or_exit(n) {
                        Ok(c) => c,
                        Err(e) => return e,
                    },
                    None => current_config(),
                };
                let body = if a == "--print-css" { css::generate_gtk4(&cfg) } else { css::generate_gtk3(&cfg) };
                print!("{}", css::wrap_block(&body));
                return ExitCode::SUCCESS;
            }
            "--reset" | "--restore-backup" => {
                let paths = apply::Paths::from_env();
                for n in apply::reset_all(&paths, args[i] == "--restore-backup") {
                    println!("{n}");
                }
                return ExitCode::SUCCESS;
            }
            "--apply-preset" => {
                i += 1;
                apply_preset = args.get(i).cloned();
            }
            "--css-only" => css_only = true,
            "--load" => {
                i += 1;
                opts.load = args.get(i).map(Into::into);
            }
            "--apply-theme" => {
                i += 1;
                apply_theme = args.get(i).cloned();
            }
            "--export-theme" => {
                i += 1;
                export_theme = args.get(i).cloned();
            }
            other if !other.starts_with('-') && opts.load.is_none() => {
                opts.load = Some(other.into());
            }
            "--preset" => {
                i += 1;
                opts.preset = args.get(i).cloned();
            }
            "--page" => {
                i += 1;
                opts.page = args.get(i).cloned();
            }
            other => {
                eprintln!("ammonite-chrome: unknown argument '{other}'\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    // --preset after --export-theme selects what to export
    if export_theme.is_some() {
        export_preset = opts.preset.take();
    }

    if let Some(out) = export_theme {
        let paths = apply::Paths::from_env();
        let cfg = match export_preset {
            Some(n) => match preset_or_exit(&n) {
                Ok(c) => c,
                Err(e) => return e,
            },
            None => {
                let mut c = apply::load_current(&paths).unwrap_or_default();
                gsettings::read_current(&mut c);
                c
            }
        };
        return match pack::save(std::path::Path::new(&out), &pack::ThemePack::from_config(cfg)) {
            Ok(()) => {
                println!("Exported {out}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("ammonite-chrome: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(file) = apply_theme {
        let paths = apply::Paths::from_env();
        let mut cfg = match pack::load(std::path::Path::new(&file)) {
            Ok(p) => p.theme,
            Err(e) => {
                eprintln!("ammonite-chrome: {e}");
                return ExitCode::FAILURE;
            }
        };
        if css_only {
            cfg.apply_gnome = false;
        }
        return match apply::apply_all(&paths, &cfg) {
            Ok(notes) => {
                for n in notes {
                    println!("{n}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("ammonite-chrome: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(name) = apply_preset {
        let paths = apply::Paths::from_env();
        let mut base = apply::load_current(&paths).unwrap_or_default();
        gsettings::read_current(&mut base);
        let mut cfg = match preset_or_exit(&name) {
            Ok(p) => p.merged_onto(&base),
            Err(e) => return e,
        };
        if css_only {
            cfg.apply_gnome = false;
        }
        return match apply::apply_all(&paths, &cfg) {
            Ok(notes) => {
                for n in notes {
                    println!("{n}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("ammonite-chrome: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let app = adw::Application::builder().application_id("com.webaugur.AmmoniteChrome").build();
    let opts = std::rc::Rc::new(opts);
    app.connect_activate(move |app| ui::build(app, &opts));
    app.run_with_args(&args[..1])
}

