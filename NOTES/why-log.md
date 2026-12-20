
### 2026-12-20 — ammonite-chrome 0.2.6: Formalize Theme Groups -> Clans (with roles) (#48)
- Replaced hardcoded Cherokee-only CLANS array in src/wallpaper.rs with dynamic discovery of Theme Groups (palette/group.json) under /usr/share/ammonite-chrome/clans/ and ~/.local/share/ammonite-chrome/clans/.
- Added data/clans/palette/group.json for Cherokee Seven Clans (100% backward compatible with existing paths and Wild Potato default).
- Added GNOME accent-color application and dynamic Ptyxis palette Name= parsing.
- Added docs/theme-groups.md documenting the Theme Group -> Clan manifest schema and packaging layout.
