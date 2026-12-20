
### 2026-12-20 — ammonite-chrome 0.2.6: Formalize Theme Groups -> Clans (with roles) (#48)
- Replaced hardcoded Cherokee-only CLANS array in src/wallpaper.rs with dynamic discovery of Theme Groups (palette/group.json) under /usr/share/ammonite-chrome/clans/ and ~/.local/share/ammonite-chrome/clans/.
- Added data/clans/palette/group.json for Cherokee Seven Clans (100% backward compatible with existing paths and Wild Potato default).
- Added GNOME accent-color application and dynamic Ptyxis palette Name= parsing.
- Added docs/theme-groups.md documenting the Theme Group -> Clan manifest schema and packaging layout.

### 2026-12-20 — ammonite-chrome 0.2.7: clan GTK palette follows GNOME light/dark live
- Bug (David): with a UNIX clan applied, toggling GNOME light/dark switched the wallpaper and Telegram, but Ammonite Files stayed dark.
- Root cause 1: apply_clan_def wrote only the palette for the mode active at Apply time (Plan 9 light, at the top of ~/.config/gtk-4.0/gtk.css), so nothing changed on toggle.
- Root cause 2: the clan block sat BEFORE the ammonite-chrome managed block ("Yaru Dark (Orange)"), which sets the Libadwaita colors as :root CSS variables (--window-bg-color #242424, --view-bg-color #1e1e1e ...). Files rendered exactly those colors (#1e1e1e view, #2a2a2a sidebar) in both modes, so the clan @define-color palette never showed at all.
- Verified in sandbox-gui on GTK 4.22.4 / Libadwaita 1.9.1: @define-color alone (clan before or after the chrome block) and gtk-dark.css did not change the window; mirroring the palette into :root variables and putting the clan block AFTER the chrome block did. !important on the variables did not help and broke parsing in some positions.
- Fix: Apply Clan writes one dynamic clan block: light palette + :root variables, then the dark palette + :root variables inside @media (prefers-color-scheme: dark). GTK re-evaluates it live, so running apps switch. The block is written at the END of gtk.css (old top block removed, user CSS and the chrome block untouched). ammonite-chrome Apply moves an existing clan block back to the end, because a first Apply appends its block at the end. Applies to every Theme Group (Cherokee and UNIX). No gtk-dark.css is used.
- Existing installs: re-click Apply Clan once after upgrading so gtk.css is rewritten in the new format.
- 2026-12-20: ammonite-chrome 0.2.8: editor window no longer forces its own StyleManager color scheme from the edited config; follows desktop light/dark (Display Mode) live like Files.
- 2026-12-20: ammonite-chrome 0.2.9: Apply Clan strips static /* BEGIN ammonite-chrome */ and /* BEGIN ammonite-clan */ blocks from ~/.config/gtk-3.0/gtk.css (user CSS outside the markers kept) so legacy GTK3 apps follow gtk-theme (Adwaita <-> Adwaita-dark), which ammonite-top-menubar 2.2-5 syncs with Light/Dark. ammonite-chrome does not write gtk-application-prefer-dark-theme or settings.ini. Existing installs: click Apply Clan once after upgrading.
