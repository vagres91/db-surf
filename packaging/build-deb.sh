#!/bin/sh
# Builds dist/db-surf_<version>_amd64.deb from target/release/db-surf.
set -eu
cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
d=target/deb/db-surf_${v}_amd64
rm -rf "$d"; mkdir -p "$d/DEBIAN" "$d/usr/bin" "$d/usr/share/applications" "$d/usr/share/doc/db-surf"
install -m755 target/release/db-surf "$d/usr/bin/db-surf"
install -m644 packaging/db-surf.desktop "$d/usr/share/applications/db-surf.desktop"
for s in 16 32 48 64 128 256 512; do install -Dm644 packaging/icons/$s/db-surf.png "$d/usr/share/icons/hicolor/${s}x${s}/apps/db-surf-browser.png"; done
install -Dm644 assets/surf-icon.svg "$d/usr/share/icons/hicolor/scalable/apps/db-surf-browser.svg"
printf 'Surf\nSource: https://github.com/vagres91/db-surf\nLicense: MPL-2.0\n' > "$d/usr/share/doc/db-surf/copyright"
cat > "$d/DEBIAN/control" <<C
Package: db-surf
Version: $v
Architecture: amd64
Maintainer: vagres91 <noreply@github.com>
Section: web
Priority: optional
Depends: libwebkit2gtk-4.1-0 (>= 2.40), libgtk-3-0t64 | libgtk-3-0, libc6 (>= 2.39), bubblewrap, xdg-dbus-proxy, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-libav
Recommends: gstreamer1.0-gl, xdg-utils
Provides: www-browser
Installed-Size: $(du -sk "$d/usr" | cut -f1)
Homepage: https://github.com/vagres91/db-surf
Description: Surf, a small private browser in DotBase style
 One bar on the left, tabs, bookmarks, history, downloads, private
 windows and a built-in ad and tracker blocker (EasyList and EasyPrivacy).
C
cat > "$d/DEBIAN/postinst" <<'P'
#!/bin/sh
set -e
command -v update-desktop-database >/dev/null && update-desktop-database -q /usr/share/applications || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true
touch /usr/share/icons/hicolor 2>/dev/null || true
P
chmod 755 "$d/DEBIAN/postinst"; cp "$d/DEBIAN/postinst" "$d/DEBIAN/postrm"
mkdir -p dist
dpkg-deb --root-owner-group --build "$d" "dist/db-surf_${v}_amd64.deb"
