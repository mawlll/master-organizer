#!/bin/sh
# Dentro il container di compilazione: collaudi, binario, pacchetto .deb.
# /src = progetto (sola lettura), /out = rilascio. Avvio: linux/build_linux.ps1
set -eu
rm -rf /work && mkdir /work && cd /src
tar --exclude=.venv --exclude=build --exclude=__pycache__ --exclude=rilascio --exclude=sito --exclude=.codegraph -cf - . | tar -xf - -C /work
cd /work/strumenti
V=$(sed -n 's/^VERSIONE = "\(.*\)"/\1/p' organizer_file.pyw | tr -d '\r')   # sorgente con a-capo Windows
# build.py fa i collaudi due volte (test_avvio apre la finestra: serve uno schermo finto)
ORGANIZER_RILASCIO=/out xvfb-run -a /venv/bin/python build.py
BIN=/out/Master-Organizer-$V-linux-x86_64

# .deb: /usr/bin/organizer + voce di menu + icona. Niente strip: rompe il binario PyInstaller.
D=/tmp/deb/organizer_${V}_amd64
rm -rf /tmp/deb && mkdir -p "$D/DEBIAN" "$D/usr/bin" "$D/usr/share/applications" "$D/usr/share/icons/hicolor/512x512/apps"
install -m755 "$BIN" "$D/usr/bin/organizer"
install -m644 /work/linux/organizer.desktop "$D/usr/share/applications/organizer.desktop"
install -m644 /work/linux/icona.png "$D/usr/share/icons/hicolor/512x512/apps/organizer.png"
KB=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<CTRL
Package: organizer
Version: $V
Architecture: amd64
Maintainer: Organizer <organizer@multiutility.space>
Installed-Size: $KB
Depends: libc6 (>= 2.35), libfontconfig1, libfreetype6
Recommends: ghostscript, pkexec | policykit-1, xdg-utils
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
echo "fatto: $BIN e organizer_${V}_amd64.deb"
