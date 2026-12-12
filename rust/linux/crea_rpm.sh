#!/bin/sh
# Pacchetto .rpm di Organizer (Rust), in un fedora pulito, dal binario gia' fatto da crea_binario.sh.
# Vale per Fedora, RHEL/Alma/Rocky e openSUSE. Stesse dipendenze grafiche del .deb: il binario le
# carica all'avvio, quindi ldd non le mostra e vanno scritte qui.
set -eu
V="$1"
BIN="/out/Master-Organizer-$V-linux-x86_64"
[ -f "$BIN" ] || { echo "manca $BIN: prima crea_binario.sh"; exit 1; }
dnf install -y -q rpm-build >/dev/null 2>&1
R=/tmp/rpmbuild
rm -rf "$R" && mkdir -p "$R/SOURCES" "$R/SPECS"
cp "$BIN" "$R/SOURCES/organizer"
tr -d '\r' < /src/linux/organizer.desktop > "$R/SOURCES/organizer.desktop"
cp /src/linux/icona.png "$R/SOURCES/organizer.png"
cp /src/LICENSE "$R/SOURCES/LICENSE"
cat > "$R/SPECS/organizer.spec" <<SPEC
Name:           organizer
Version:        $V
Release:        1
Summary:        File tools: bulk rename, duplicates, sort, cleanup, PDF and comics
License:        GPL-3.0-or-later
URL:            https://master-organizer.multiutility.space
BuildArch:      x86_64
AutoReqProv:    no
# per nome di libreria, non di pacchetto: i pacchetti si chiamano diversamente su Fedora e openSUSE
Requires:       libGL.so.1()(64bit), libEGL.so.1()(64bit), libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), libX11.so.6()(64bit), libXcursor.so.1()(64bit), libXi.so.6()(64bit), libXrandr.so.2()(64bit)
Recommends:     mesa-dri-drivers, Mesa-dri, xdg-desktop-portal, xdg-utils, ghostscript, polkit

%description
One window for bulk rename with undo, duplicate finder, move and sort,
cleanup, PDF compression with Ghostscript, folders to CBZ, disk analysis,
and installing a list of programs with apt, dnf or pacman.

%prep
%build
%install
install -Dm755 %{_sourcedir}/organizer %{buildroot}/usr/bin/organizer
install -Dm644 %{_sourcedir}/organizer.desktop %{buildroot}/usr/share/applications/organizer.desktop
install -Dm644 %{_sourcedir}/organizer.png %{buildroot}/usr/share/icons/hicolor/512x512/apps/organizer.png
install -Dm644 %{_sourcedir}/LICENSE %{buildroot}/usr/share/doc/organizer/LICENSE

%files
/usr/bin/organizer
/usr/share/applications/organizer.desktop
/usr/share/icons/hicolor/512x512/apps/organizer.png
/usr/share/doc/organizer/LICENSE
SPEC
rpmbuild -bb --define "_topdir $R" --define "_binary_payload w19.xzdio" "$R/SPECS/organizer.spec" >/dev/null
P="organizer-${V}-1.x86_64.rpm"
cp "$R/RPMS/x86_64/$P" /out/
cd /out && sha256sum "$P" > "$P.sha256"
echo "fatto: $P"
