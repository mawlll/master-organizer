#!/bin/sh
# Pacchetto .deb di Organizer (Rust), in un debian:12 pulito, dal binario gia' fatto da crea_binario.sh.
# Il binario chiede solo la glibc; la grafica (OpenGL/EGL, X11 o Wayland) la carica all'avvio:
# per questo le librerie grafiche stanno fra le dipendenze anche se ldd non le mostra.
set -eu
V="$1"
BIN="/out/Master-Organizer-$V-linux-x86_64"
[ -f "$BIN" ] || { echo "manca $BIN: prima crea_binario.sh"; exit 1; }
D="/tmp/deb/organizer_${V}_amd64"
rm -rf /tmp/deb && mkdir -p "$D/DEBIAN" "$D/usr/bin" "$D/usr/share/applications" "$D/usr/share/icons/hicolor/512x512/apps"
install -m755 "$BIN" "$D/usr/bin/organizer"
tr -d '\r' < /src/linux/organizer.desktop > "$D/usr/share/applications/organizer.desktop"
chmod 644 "$D/usr/share/applications/organizer.desktop"
install -m644 /src/linux/icona.png "$D/usr/share/icons/hicolor/512x512/apps/organizer.png"
KB=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<CTRL
Package: organizer
Version: $V
Architecture: amd64
Maintainer: Organizer <organizer@multiutility.space>
Installed-Size: $KB
Depends: libc6 (>= 2.28), libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libxcursor1, libxi6, libxrandr2
Recommends: libgl1-mesa-dri, libwayland-client0, libwayland-cursor0, libwayland-egl1, xdg-desktop-portal, xdg-utils, ghostscript, pkexec | policykit-1
Suggests: fonts-noto-cjk
Section: utils
Priority: optional
Homepage: https://master-organizer.multiutility.space
Description: file tools: bulk rename, duplicates, sort, cleanup, PDF and comics
 One window for bulk rename with undo, duplicate finder, move and sort,
 cleanup, PDF compression with Ghostscript, folders to CBZ, disk analysis,
 and installing a list of programs with apt or pacman.
CTRL
dpkg-deb --root-owner-group -Zxz --build "$D" "/out/organizer_${V}_amd64.deb" >/dev/null
cd /out && sha256sum "organizer_${V}_amd64.deb" > "organizer_${V}_amd64.deb.sha256"
echo "fatto: organizer_${V}_amd64.deb"
