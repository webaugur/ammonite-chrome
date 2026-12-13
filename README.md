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

Pages are horizontal tabs under the headerbar: Colors, Chrome, GNOME, Presets, CSS, Output, Legacy.
(--page accepts the short tab names or the original names.)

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


## .theme packs

A .theme file is a ZIP archive: manifest.json, theme.json (every editor setting) and optional
assets/... entries (preserved on re-export, not installed yet). Plain JSON presets still load.

    ammonite-chrome ~/my.theme            # or --load ~/my.theme : open the GUI with it loaded
    ammonite-chrome --apply-theme ~/my.theme [--css-only]
    ammonite-chrome --export-theme ~/my.theme [--preset nord-dark]

## Mutter tab

The "Mutter" tab edits org.gnome.mutter (Window Placement & Behavior, Workspaces,
Display, Input & Responsiveness). Values are read from the current settings, stored
in the theme JSON / .theme pack under "mutter", and written on Apply when
"Apply GNOME Appearance settings on Apply" is on. output-luminance is shown read-only.

## Sounds (0.2.0)

The Sounds tab (ammonite-chrome --page sounds) controls com.webaugur.ammonite.sounds:
theme (Cherokee default, Platinum, Yaru, Freedesktop), volume, spatial placement,
Invert Left/Right, Invert Up/Down, the mouse air whoosh and per-event switches, with
test buttons. The ammonite-sounds@webaugur.com GNOME Shell extension forwards window,
workspace, overview and pointer events to ammonite-soundd (systemd user service),
which mixes them into one 3-channel PipeWire stream: FL top-left, FR top-right,
FC bottom-center, equal-power barycentric weights plus a small ITD and tone tilt.
Sound themes are synthesized by data/sounds/synth-themes.py (no samples).
