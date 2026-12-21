#!/bin/sh
# Organizer (Rust) per macOS: collaudi due volte, app firmata ad hoc, prova dell'app, .dmg.
# Gira su un Mac (GitHub Actions: .github/workflows/macos-rust.yml), dalla radice del progetto.
# Uso: sh rust/mac/crea_dmg.sh [arm64|x86_64] [collaudi|app|tutto]   (senza niente: quella di questo Mac; x86_64 su un
# Mac Apple Silicon si compila li' e gira, collaudi compresi, sotto Rosetta)
# Esce in rilascio/Master-Organizer-<versione>-macos-<arm64|x86_64>.dmg con la sua impronta SHA-256.
set -eu
RADICE=$(pwd)
cd "$RADICE/rust"
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '\r')
[ -n "$V" ] || { echo "versione non trovata in rust/Cargo.toml"; exit 1; }
ARCH=${1:-$(uname -m)}                          # arm64 (Apple Silicon) o x86_64 (Intel)
case "$ARCH" in
  arm64) BERSAGLIO=aarch64-apple-darwin ;;
  x86_64) BERSAGLIO=x86_64-apple-darwin ;;
  *) echo "architettura sconosciuta: $ARCH"; exit 1 ;;
esac
PARTE=${2:-tutto}                              # la CI fa collaudi e app in due lavori paralleli
case "$PARTE" in collaudi|app|tutto) ;; *) echo "parte sconosciuta: $PARTE"; exit 1 ;; esac
export CARGO_TARGET_DIR="$RADICE/rust/target-mac"
LAVORO=$(mktemp -d)
trap 'rm -rf "$LAVORO"' EXIT

# collaudi: verdi due volte di fila, con dati e Cestino solo in cartelle temporanee
export ORGANIZER_SENZA_RETE=1
if [ "$PARTE" != app ]; then
for giro in 1 2; do
  echo "collaudi, giro $giro"
  cargo test -q --locked --target "$BERSAGLIO" -p organizer-core --features tutto
  cargo test -q --locked --target "$BERSAGLIO" -p organizer --lib
done
fi
[ "$PARTE" != collaudi ] || exit 0
cargo build -q --release --locked --target "$BERSAGLIO" -p organizer
BIN="$CARGO_TARGET_DIR/$BERSAGLIO/release/organizer"
[ "$(lipo -archs "$BIN")" = "$ARCH" ] || { echo "architettura del programma sbagliata: $(lipo -archs "$BIN")"; exit 1; }

# icona dal PNG di sempre
SET="$LAVORO/Organizer.iconset"
mkdir "$SET"
for t in 16 32 128 256 512; do
  sips -z $t $t "$RADICE/linux/icona.png" --out "$SET/icon_${t}x${t}.png" >/dev/null
  d=$((t * 2))
  sips -z $d $d "$RADICE/linux/icona.png" --out "$SET/icon_${t}x${t}@2x.png" >/dev/null
done

# l'app: stesso identificativo della versione Python, cosi' macOS la vede come la stessa app
APP="$RADICE/rilascio/mac/Organizer.app"
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m755 "$BIN" "$APP/Contents/MacOS/Organizer"
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Organizer.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Master Organizer</string>
  <key>CFBundleDisplayName</key><string>Master Organizer</string>
  <key>CFBundleIdentifier</key><string>space.multiutility.organizer</string>
  <key>CFBundleExecutable</key><string>Organizer</string>
  <key>CFBundleIconFile</key><string>Organizer</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$V</string>
  <key>CFBundleVersion</key><string>$V</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>Master Organizer presses the shortcut you click in the Information section.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

# prova dell'app: --version, riga di comando, finestra ancora aperta dopo 10 s e nessuna riga
# «Organizer: grafica» (se nessuna grafica parte, l'app lo scrive li' prima di mostrare l'avviso)
PROVA="$LAVORO/prova"
mkdir -p "$PROVA/dati" "$PROVA/cartella"
printf 'uguale' > "$PROVA/cartella/a.txt"
printf 'uguale' > "$PROVA/cartella/b.txt"
export ORGANIZER_DATI="$PROVA/dati" ORGANIZER_LINGUA=it
ESEGUIBILE="$APP/Contents/MacOS/Organizer"
[ "$("$ESEGUIBILE" --version)" = "organizer $V" ] || { echo "--version inatteso"; exit 1; }
"$ESEGUIBILE" --json duplicati contenuto "$PROVA/cartella" > "$LAVORO/cli.txt" 2>&1 || { cat "$LAVORO/cli.txt"; exit 1; }
grep -q "b.txt" "$LAVORO/cli.txt" || { echo "riga di comando: doppione non trovato"; cat "$LAVORO/cli.txt"; exit 1; }
"$ESEGUIBILE" > "$LAVORO/finestra.txt" 2>&1 &
PID=$!
sleep 10
if ! kill -0 $PID 2>/dev/null; then
  echo "la finestra si e' chiusa da sola:"; cat "$LAVORO/finestra.txt"; exit 1
fi
kill $PID; wait $PID 2>/dev/null || true
if grep -E "Organizer: grafica|panicked" "$LAVORO/finestra.txt"; then exit 1; fi
unset ORGANIZER_DATI ORGANIZER_LINGUA

# .dmg con l'app e il collegamento ad Applicazioni
mkdir "$LAVORO/dmg"
cp -R "$APP" "$LAVORO/dmg/"
ln -s /Applications "$LAVORO/dmg/Applications"
F="Master-Organizer-$V-macos-$ARCH.dmg"
rm -f "$RADICE/rilascio/$F"
hdiutil create -volname "Master Organizer $V" -srcfolder "$LAVORO/dmg" -fs HFS+ -format UDZO -ov "$RADICE/rilascio/$F" >/dev/null

# il .dmg si apre e dentro c'e' l'app che risponde
MONTA="$LAVORO/monta"
mkdir "$MONTA"
hdiutil attach -nobrowse -readonly -mountpoint "$MONTA" "$RADICE/rilascio/$F" >/dev/null
"$MONTA/Organizer.app/Contents/MacOS/Organizer" --version
hdiutil detach "$MONTA" >/dev/null

cd "$RADICE/rilascio"
shasum -a 256 "$F" > "$F.sha256"
cat "$F.sha256"
ls -l "$F"
