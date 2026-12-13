#!/usr/bin/env bash
# Build a standalone Debian package of ammonite-chrome.
# Output: packaging/out/ammonite-chrome_<cargo-version>-1_amd64.deb
# Needs no root: uses dpkg-deb --root-owner-group. Installs nothing.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

PKG=ammonite-chrome
DEBVER_SUFFIX=1
VERSION="$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml | head -1)"
[ -n "$VERSION" ] || { echo "cannot read version from Cargo.toml" >&2; exit 1; }
ARCH="$(dpkg --print-architecture)"
OUT="$ROOT/packaging/out"
DEB="$OUT/${PKG}_${VERSION}-${DEBVER_SUFFIX}_${ARCH}.deb"

if [ "${SKIP_BUILD:-0}" != 1 ]; then
  nice -n19 ionice -c3 cargo build --release --locked -j8
fi
BIN="$ROOT/target/release/$PKG"
[ -x "$BIN" ] || { echo "missing $BIN" >&2; exit 1; }

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
D="$STAGE/root"
install -d -m 755 "$D/DEBIAN" "$D/usr/bin" \
  "$D/usr/share/applications" "$D/usr/share/mime/packages" \
  "$D/usr/share/doc/$PKG"

install -m 755 "$BIN" "$D/usr/bin/$PKG"
strip --strip-unneeded "$D/usr/bin/$PKG" 2>/dev/null || true
install -m 644 "$ROOT/data/com.webaugur.AmmoniteChrome.desktop" \
  "$D/usr/share/applications/com.webaugur.AmmoniteChrome.desktop"
install -m 644 "$ROOT/packaging/ammonite-chrome.xml" \
  "$D/usr/share/mime/packages/ammonite-chrome.xml"
install -m 644 "$ROOT/packaging/copyright" "$D/usr/share/doc/$PKG/copyright"
if [ -f "$ROOT/README.md" ]; then
  install -m 644 "$ROOT/README.md" "$D/usr/share/doc/$PKG/README.md"
fi
cat > "$D/usr/share/doc/$PKG/changelog.Debian" <<EOF
$PKG ($VERSION-$DEBVER_SUFFIX) unstable; urgency=low

  * Standalone test package built from Cargo.toml version $VERSION.

 -- David Norris <david@localhost>  $(date -R)
EOF
gzip -9n "$D/usr/share/doc/$PKG/changelog.Debian"
chmod 644 "$D/usr/share/doc/$PKG/changelog.Debian.gz"

# Sounds: daemon, schema, user service (auto-started with the session),
# GNOME Shell extension, Cherokee + Platinum sound themes, app icon.
install -m 755 "$ROOT/target/release/ammonite-soundd" "$D/usr/bin/ammonite-soundd"
strip --strip-unneeded "$D/usr/bin/ammonite-soundd" 2>/dev/null || true
install -D -m 644 "$ROOT/data/sounds/com.webaugur.ammonite.sounds.gschema.xml" "$D/usr/share/glib-2.0/schemas/com.webaugur.ammonite.sounds.gschema.xml"
install -D -m 644 "$ROOT/data/sounds/ammonite-soundd.service" "$D/usr/lib/systemd/user/ammonite-soundd.service"
install -d -m 755 "$D/usr/lib/systemd/user/graphical-session.target.wants"
ln -s ../ammonite-soundd.service "$D/usr/lib/systemd/user/graphical-session.target.wants/ammonite-soundd.service"
EXT="$D/usr/share/gnome-shell/extensions/ammonite-sounds@webaugur.com"
install -d -m 755 "$EXT"
install -m 644 "$ROOT/data/sounds/extension/metadata.json" "$ROOT/data/sounds/extension/extension.js" "$EXT/"
for t in ammonite-cherokee ammonite-platinum; do
  install -d -m 755 "$D/usr/share/sounds/$t/stereo"
  install -m 644 "$ROOT/data/sounds/themes/$t/index.theme" "$D/usr/share/sounds/$t/index.theme"
  install -m 644 "$ROOT/data/sounds/themes/$t/stereo/"*.wav "$D/usr/share/sounds/$t/stereo/"
done
install -D -m 644 "$ROOT/data/com.webaugur.AmmoniteChrome.svg" "$D/usr/share/icons/hicolor/scalable/apps/com.webaugur.AmmoniteChrome.svg"

# Seven Clans art (wallpapers, icon themes, GTK + Ptyxis palettes) for the Wallpaper page.
install -d -m 755 "$D/usr/share/ammonite-chrome"
cp -r "$ROOT/data/clans" "$D/usr/share/ammonite-chrome/clans"
chmod -R u=rwX,go=rX "$D/usr/share/ammonite-chrome/clans"

# Runtime Depends from the binary's shared library links.
mkdir -p "$STAGE/debian"
printf 'Source: %s\n\nPackage: %s\nArchitecture: %s\n' "$PKG" "$PKG" "$ARCH" > "$STAGE/debian/control"
SHLIBS="$(cd "$STAGE" && dpkg-shlibdeps -O -e"$D/usr/bin/$PKG" -e"$D/usr/bin/ammonite-soundd" 2>"$STAGE/shlibdeps.err" | sed -n 's/^shlibs:Depends=//p')"
cat "$STAGE/shlibdeps.err" >&2 || true
[ -n "$SHLIBS" ] || { echo "dpkg-shlibdeps produced no Depends" >&2; exit 1; }
if printf '%s' "$SHLIBS" | grep -qi ammonite; then
  echo "refusing: Depends mentions an Ammonite package: $SHLIBS" >&2; exit 1
fi

INSTALLED_SIZE="$(du -k -s --exclude=DEBIAN "$D" | cut -f1)"

cat > "$D/DEBIAN/control" <<EOF
Package: $PKG
Version: $VERSION-$DEBVER_SUFFIX
Architecture: $ARCH
Maintainer: David Norris <david@localhost>
Section: utils
Priority: optional
Installed-Size: $INSTALLED_SIZE
Depends: $SHLIBS, pipewire-bin
Recommends: gsettings-desktop-schemas, ffmpeg
Description: Theme editor for GNOME 50 / GTK4 / Libadwaita
 ammonite-chrome edits Libadwaita named colors, window chrome and geometry,
 GNOME 50 appearance (color scheme, accent, fonts, icons, button layout) and
 legacy GTK3 theme settings, with a live preview. Changes are only written on
 Apply, after a timestamped backup, inside a marked gtk.css block.
 .
 Settings can be bundled into a single .theme pack (a ZIP archive), which can
 be opened from the file manager. The package is standalone and does not
 depend on any other Ammonite component.
 .
 The Sounds tab adds Cherokee and Platinum event sound themes, a GNOME
 Shell extension and the ammonite-soundd user service, which places window
 sounds and a mouse air whoosh on a FL/FR/FC screen triangle.
EOF
chmod 644 "$D/DEBIAN/control"

chmod -R go-w,a+rX "$D"
mkdir -p "$OUT"
rm -f "$DEB"
dpkg-deb --root-owner-group --build "$D" "$DEB" >/dev/null
echo "built $DEB"
dpkg-deb -I "$DEB"
