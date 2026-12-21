#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
# Crea un'immagine NTFS vera con file noti, ne cancella una parte e scrive le loro impronte.
#   docker run --rm --privileged -v "<cartella>:/fuori" -v "<questa cartella>:/qui:ro" debian:13-slim sh /qui/crea_immagine.sh
# I collaudi `dal_vero_*` la usano con ORGANIZER_PROVA_NTFS=<cartella>.
set -e
apt-get update -qq >/dev/null && apt-get install -y -qq ntfs-3g attr python3 >/dev/null
I=/tmp/ntfs.img
truncate -s 256M "$I"
mkntfs -q -F -Q -L Prova "$I"
mkdir -p /m /veri
ntfs-3g -o compression "$I" /m
python3 - <<'P'
import os, random
random.seed(7)
v = "/veri"
def scrivi(nome, b):
    p = os.path.join(v, nome); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "wb").write(b)
scrivi("Foto/mare.jpg", b"\xff\xd8\xff\xe0" + random.randbytes(3_000_001))
scrivi("Foto/Estate 2026/città.png", b"\x89PNG\r\n\x1a\n" + random.randbytes(700_000))
scrivi("Documenti/piccolo.txt", "due righe, è tutto dentro la MFT\n".encode())
scrivi("Documenti/lettera.pdf", b"%PDF-1.7\n" + random.randbytes(123_456))
scrivi("frammentato.zip", b"PK\x03\x04" + random.randbytes(6_000_000))
for i in range(300):
    scrivi(f"Tanti/file {i:03}.dat", random.randbytes(random.randrange(2000, 40_000)))
P
mkdir -p "/m/Foto/Estate 2026" /m/Documenti /m/Tanti /m/compressi /m/restano
cp /veri/Foto/mare.jpg /m/Foto/
cp "/veri/Foto/Estate 2026/città.png" "/m/Foto/Estate 2026/"
cp /veri/Documenti/* /m/Documenti/
cp /veri/Tanti/* /m/Tanti/
# una cartella compressa: i file nuovi nascono compressi
setfattr -h -v 0x00080000 -n system.ntfs_attrib /m/compressi 2>/dev/null || true
python3 - <<'P'
# scritture alternate fra due file: tutti e due restano a pezzetti
a = open("/veri/frammentato.zip", "rb").read()
import os
with open("/m/frammentato.zip", "wb", 0) as x, open("/m/restano/disturbo.bin", "wb", 0) as y:
    for i in range(0, len(a), 8192):
        x.write(a[i:i+8192]); os.fsync(x.fileno()); y.write(b"z" * 8192); os.fsync(y.fileno())
testo = ("riga che si ripete molte volte, " * 40 + "\n").encode()
b = b"".join(testo + str(i).encode() for i in range(3000))
open("/veri/relazione.txt", "wb").write(b); open("/m/compressi/relazione.txt", "wb").write(b)
P
sync
rm -r "/m/Foto" /m/Documenti /m/Tanti /m/frammentato.zip /m/compressi/relazione.txt
sync; umount /m
ntfsundelete "$I" -s 2>/dev/null | tail -n 1 || true
cp "$I" /fuori/ntfs.img
rm -rf /fuori/veri && cp -r /veri /fuori/veri
echo fatto
