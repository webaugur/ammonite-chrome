# ammonite-chrome

Theme editor for GNOME 50 (GTK 4.22 / Libadwaita 1.9), written in Rust (gtk4-rs 0.11, libadwaita-rs 0.9).
Part of the Ammonite desktop on Tower5810.

## Run

    ~/Documents/Grok_Automation/ammonite-chrome/target/release/ammonite-chrome
    ammonite-chrome --preset yaru-dark-orange      # start with a preset loaded (nothing written)
    ammonite-chrome --page legacy                  # open a page directly
    ammonite-chrome --list-presets | --print-css NAME | --print-gtk3-css NAME
    ammonite-chrome --apply-preset NAME [--css-only] | --reset | --restore-backup

## Pages

GNOME 50 (main):
- Colors: all 42 Libadwaita named colors as CSS custom properties (--accent-bg-color, ...), with
  per-row override toggle, RGBA color picker, hex/rgba readout and reset.
- Chrome and Geometry: window radius, control/card radius, headerbar height, sidebar width/border,
  scrollbar slider width, flat vs. subtly bordered surfaces.
- GNOME 50 Appearance: color-scheme, accent-color, animations, icon/cursor theme, fonts, text scaling,
  hinting, antialiasing, button-layout, and every boolean/enum key of com.webaugur.ammonite.preferences.
  Read on start, written only on Apply (switch: "Apply GNOME Appearance settings on Apply").
- Presets: 8 built-ins, save/load to ~/.config/ammonite-chrome/presets, import/export JSON.
- Custom CSS, Generated CSS.

Legacy (GTK3 and older only):
- gtk-theme selector, sync to ~/.config/gtk-3.0/gtk.css, extra GTK3-only CSS, generated GTK3 block.

## Safety

Apply backs up the target to ~/.config/ammonite-chrome/backups/ and replaces only the text between
/* BEGIN ammonite-chrome */ and /* END ammonite-chrome */. Reset removes only that block or restores
the newest backup. The live preview uses an in-app CSS provider scoped to .ac-preview.

## Build / test

    nice -n19 ionice -c3 cargo build --release -j8
    nice -n19 ionice -c3 cargo test -j8

