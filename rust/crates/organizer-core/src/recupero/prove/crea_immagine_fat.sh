#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
# Crea file veri con programmi veri (ffmpeg, ImageMagick, 7z), li mette in due immagini (FAT32 ed
# exFAT) e li cancella tutti: la ricerca deve ritrovarli, la profonda anche dal solo contenuto.
#   docker run --rm --privileged -v "<cartella>:/fuori" -v "<questa cartella>:/qui:ro" debian:13-slim sh /qui/crea_immagine_fat.sh
# La usa il collaudo `fat_dal_vero` con ORGANIZER_PROVA_NTFS=<cartella>. Fa fat32.img ed exfat.img con gli stessi file.
set -e
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends dosfstools exfatprogs exfat-fuse ffmpeg imagemagick 7zip zip qpdf python3 python3-pil sqlite3 >/dev/null 2>&1
mkdir -p /veri && cd /veri
FF="ffmpeg -hide_banner -loglevel error -y"
F="-f lavfi -i testsrc2=size=640x360:rate=25:duration=12"
A="-f lavfi -i anoisesrc=d=12:c=pink:r=44100"
$FF $F $A -c:v libx264 -preset ultrafast -c:a aac video.mp4
$FF $F $A -c:v libx264 -preset ultrafast -c:a aac -movflags +faststart veloce.mp4
$FF $F $A -c:v libx264 -preset ultrafast -c:a aac -f mov video.mov
$FF $F $A -c:v libx264 -preset ultrafast -c:a libmp3lame video.mkv
$FF $F $A -c:v libvpx -b:v 2M -deadline realtime -c:a libopus video.webm
$FF $F $A -c:v mpeg4 -b:v 3M -c:a libmp3lame video.avi
$FF $F $A -c:v wmv2 -b:v 2M -c:a wmav2 video.wmv
$FF $F $A -c:v libx264 -preset ultrafast -c:a ac3 -mpegts_m2ts_mode 1 video.m2ts
$FF $A -c:a libmp3lame -b:a 192k musica.mp3
$FF $F $A -c:v mpeg2video -b:v 2M -c:a mp2 -f mpegts tv.ts
$FF $A -c:a libmp3lame -b:a 128k -id3v2_version 0 -write_id3v1 1 -metadata title=prova senza_etichetta.mp3
$FF $A -c:a flac musica.flac
$FF $A -c:a libvorbis musica.ogg
$FF $A -c:a libopus musica.opus
$FF $A -c:a aac musica.m4a
$FF $A musica.wav
$FF $A -c:a wmav2 musica.wma
python3 - <<'P'
import random, os
from PIL import Image
random.seed(3)
def img(w, h):
    piccola = Image.frombytes("RGB", (w // 8, h // 8), random.randbytes(w // 8 * (h // 8) * 3))
    return piccola.resize((w, h), Image.BICUBIC)
a = img(2400, 1600)
a.save("foto.jpg", quality=92); a.save("progressiva.jpg", quality=85, progressive=True)
e = Image.Exif(); e[0x10f] = "Prova"; e[0x132] = "2026:12:20 10:00:00"
a.save("con_dati.jpg", exif=e, quality=90)
img(800, 600).save("immagine.png"); img(640, 480).save("immagine.webp", quality=80); img(640, 480).save("immagine.bmp")
img(640, 480).save("grezza.tif"); img(640, 480).save("compressa.tif", compression="tiff_lzw")
g = [img(320, 240).quantize() for _ in range(6)]
g[0].save("animata.gif", save_all=True, append_images=g[1:])
img(400, 300).save("foglio.pdf")
open("testo.txt", "w").write("ciao\n" * 3000)
P
convert foto.jpg -resize 50% disegno.psd
qpdf --linearize foglio.pdf web.pdf
zip -q -r archivio.zip testo.txt immagine.png
cat testo.txt | zip -q flusso.zip -
7z a -bso0 archivio.7z testo.txt immagine.png
mkdir -p /tmp/d/word /tmp/d/_rels && cd /tmp/d && echo '<a/>' >'[Content_Types].xml' && head -c 90000 /dev/urandom >word/document.xml && zip -q -r /veri/relazione.docx '[Content_Types].xml' _rels word && cd /veri
mkdir -p /tmp/e && cd /tmp/e && printf 'application/epub+zip' >mimetype && head -c 70000 /dev/urandom >capitolo.xhtml && zip -q -X0 /veri/libro.epub mimetype && mkdir META-INF && echo '<container/>' >META-INF/container.xml && zip -q -r /veri/libro.epub META-INF capitolo.xhtml && cd /veri
sqlite3 dati.sqlite "create table t(a); with recursive c(x) as (select 1 union all select x+1 from c where x<5000) insert into t select hex(randomblob(20)) from c;"
rm testo.txt # un testo non ha un inizio riconoscibile
mkdir -p sotto/dentro && head -c 300000 /dev/urandom >sotto/dentro/dati.bin && cp video.mp4 sotto/dentro/copia.mp4
for TIPO in fat32 exfat; do
  I=/tmp/$TIPO.img
  truncate -s 256M "$I"
  if [ $TIPO = fat32 ]; then mkfs.vfat -F 32 -s 8 -n PROVA "$I" >/dev/null; else mkfs.exfat -L PROVA "$I" >/dev/null; fi
  mkdir -p /m && if [ $TIPO = fat32 ]; then mount -o loop "$I" /m; else L=$(losetup -f --show "$I") && mount.exfat-fuse "$L" /m; fi
  # sporco di prima, perche' lo spazio libero vero non e' tutto zeri
  head -c 150M /dev/urandom >/m/sporco && sync && rm /m/sporco && sync
  cp -r /veri/* /m/ && sync && rm -r /m/* && sync && umount /m
  [ -z "$L" ] || losetup -d "$L"
  cp "$I" /fuori/$TIPO.img
  # formattato di nuovo (veloce): le cartelle spariscono, i dati restano
  [ $TIPO != fat32 ] || { mkfs.vfat -F 32 -s 8 -n PROVA "$I" >/dev/null 2>&1; cp "$I" /fuori/formattata.img; }
done
rm -rf /fuori/veri && cp -r /veri /fuori/veri
echo fatto
