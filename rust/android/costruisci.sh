#!/bin/sh
# Costruisce l'APK firmato di Organizer. Gira DENTRO il contenitore organizer_android:
#
#   MSYS_NO_PATHCONV=1 docker run --rm \
#     -v "$PWD/rust:/src/rust" \
#     -v organizer_android_cargo:/home/costruttore/.cargo/registry \
#     -v organizer_android_target:/target \
#     -v organizer_android_gradle:/home/costruttore/.gradle \
#     -v "$USERPROFILE/.organizer-firma/apk:/firma" \
#     organizer_android sh /src/rust/android/costruisci.sh
#
# La chiave di firma dell'APK sta FUORI dal progetto (/firma = %USERPROFILE%\.organizer-firma\apk),
# separata da quella degli aggiornamenti del PC. Se manca la crea, con una password a caso scritta
# accanto: non si stampa mai. Perderla = gli aggiornamenti dell'app non si installano piu' sopra.
# Esce in rust/android/uscita/Organizer-<versione>.apk.
set -eu
cd /src/rust
# la versione dell'APK sta in android/versione.properties, indipendente da quella del PC
# su Windows git puo' dare al file le fini riga CRLF: il ritorno a capo finirebbe nel nome dell'APK
VERSIONE=$(sed -n 's/^nome=//p' android/versione.properties | tr -d '\r')
CODICE=$(sed -n 's/^codice=//p' android/versione.properties | tr -d '\r')
LIBS=/src/rust/android/app/src/main/jniLibs
USCITA=/src/rust/android/uscita
BT=/opt/android/build-tools/35.0.0

echo "APK $VERSIONE (codice $CODICE): nucleo Rust per arm64-v8a e armeabi-v7a"
rm -rf "$LIBS"
cargo ndk -q -P 26 -t arm64-v8a -t armeabi-v7a -o "$LIBS" build --release -p organizer-android

echo "app"
cd /src/rust/android
gradle -q --no-daemon assembleRelease -Pversione="$VERSIONE" -Pcodice="$CODICE"

if [ ! -f /firma/organizer-apk.p12 ]; then
    echo "chiave di firma nuova in /firma"
    umask 077
    head -c 48 /dev/urandom | base64 | tr -d '/+=\n' | head -c 40 > /firma/password
    keytool -genkeypair -keystore /firma/organizer-apk.p12 -storetype PKCS12 -alias organizer \
        -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Organizer" \
        -storepass:file /firma/password -keypass:file /firma/password >/dev/null 2>&1
fi

mkdir -p "$USCITA"
APK="$USCITA/Organizer-$VERSIONE.apk"
"$BT/zipalign" -f -p 4 app/build/outputs/apk/release/app-release-unsigned.apk /tmp/allineato.apk
"$BT/apksigner" sign --ks /firma/organizer-apk.p12 --ks-key-alias organizer \
    --ks-pass file:/firma/password --out "$APK" /tmp/allineato.apk
rm -f "$APK.idsig"
"$BT/apksigner" verify --print-certs "$APK" | grep -i "SHA-256 digest" | head -1
ls -l "$APK"
