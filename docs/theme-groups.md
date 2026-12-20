# Ammonite Theme Groups and Clans

Ammonite OS organizes desktop themes into a two-level hierarchy:

1. **Top-Level Theme Group** (e.g., `cherokee`, `unix`) — a cohesive visual family owning a base icon theme (`Ammonite-<Group>`) and a `group.json` manifest.
2. **Clans (with roles)** — named sub-themes within a Theme Group, each defining a role, GNOME accent color, paired light/dark `2560x1440` wallpapers, per-clan folder icon theme (`Ammonite-<Group>-<ClanSuffix>`), libadwaita GTK4 light/dark CSS palettes, and a Ptyxis terminal palette.

## Directory Layout

System theme groups live under `/usr/share/ammonite-chrome/clans/<group_id>/` (and user groups may be placed under `~/.local/share/ammonite-chrome/clans/<group_id>/`):

```text
/usr/share/ammonite-chrome/clans/<group_id>/
├── palette/
│   ├── group.json                      # Theme Group + Clans manifest (required)
│   ├── clans-palette.json              # Optional extended palette metadata
│   ├── gtk/
│   │   ├── <clan_id>-light.css         # Libadwaita @define-color light palette
│   │   └── <clan_id>-dark.css          # Libadwaita @define-color dark palette
│   └── ptyxis/
│       └── <Group>-<clan_id>.palette   # Ptyxis terminal palette (Name=... header)
├── wallpapers/
│   ├── <clan_id>-light.jpg             # 2560x1440 light wallpaper
│   ├── <clan_id>-dark.jpg              # 2560x1440 dark wallpaper
│   └── ammonite-<group_id>-wallpapers.xml
└── icons/
    ├── Ammonite-<Group>/               # Base icon theme (Inherits=Adwaita,hicolor)
    └── Ammonite-<Group>-<ClanSuffix>/  # Per-clan folder icons (Inherits=Ammonite-<Group>,...)
```

> **Backward compatibility:** The built-in `cherokee` Theme Group stays at `/usr/share/ammonite-chrome/clans/` (with `/usr/share/ammonite-chrome/clans/palette/group.json`) so existing dconf defaults (`wildpotato-light.jpg` / `wildpotato-dark.jpg`) and `/usr/share/icons/Ammonite-Cherokee*` symlinks continue to work unchanged.

## Manifest Schema (`palette/group.json`)

Each Theme Group provides `palette/group.json` (or `group.json` at the group root):

- `id` (string): lowercase identifier (`cherokee`, `unix`, ...)
- `name` (string): short display name (`Cherokee`, `UNIX`)
- `title` (string): full display title (`Ammonite UNIX Thirteen Clans`)
- `default_clan` (optional string): default clan `id` when selecting this group
- `description` (string): short summary of the Theme Group
- `base_icon_theme` (string): base icon theme directory name (`Ammonite-UNIX`)
- `clans` (array): ordered list of clan objects:
  - `id`, `name`, `icon_suffix`, `icon_theme`
  - `role` (full role description) and `short` (concise card subtitle)
  - `accent_color`: `{ "gnome": "blue|teal|green|yellow|orange|red|pink|purple|slate", "hex": "#1d5fa8" }`
  - `color` (swatch hex), `description` (optional detail)
  - `wallpaper_light`, `wallpaper_dark`, `gtk_light`, `gtk_dark`, `ptyxis_palette` (paths relative to the group root)

## Packaging a New Theme Group

1. Ship the group directory at `/usr/share/ammonite-chrome/clans/<group_id>/`.
2. Symlink `/usr/share/icons/Ammonite-<Group>*` -> `/usr/share/ammonite-chrome/clans/<group_id>/icons/Ammonite-<Group>*` (zero file duplication, never touch `hicolor`).
3. Symlink `/usr/share/backgrounds/ammonite-<group_id>/*.jpg` -> `/usr/share/ammonite-chrome/clans/<group_id>/wallpapers/*.jpg` and `/usr/share/gnome-background-properties/ammonite-<group_id>-wallpapers.xml` so GNOME Settings Appearance lists the wallpapers too.
4. `ammonite-chrome` discovers the installed Theme Group automatically on startup.

## Light/dark switching (GTK4 / Libadwaita)

Since ammonite-chrome 0.2.7, **Apply Clan** writes one clan block (BEGIN/END ammonite-clan markers)
at the end of ~/.config/gtk-4.0/gtk.css containing both palettes: the clan's light palette
plus a :root mirror of its colors as CSS variables, then the dark palette and its :root
mirror inside a "@media (prefers-color-scheme: dark)" block. GTK 4.22 re-evaluates that media query live when
GNOME color-scheme changes, so running Libadwaita apps (Ammonite Files, etc.) switch with the wallpaper.
The block goes last because later :root declarations win, and the ammonite-chrome managed block sets the
same variables. Applying a preset in ammonite-chrome moves the clan block back to the end.
