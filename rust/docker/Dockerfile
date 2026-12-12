# Organizer in un contenitore, aperto dal browser: http://localhost:6080
# Dentro: schermo virtuale (Xvfb) + openbox + x11vnc + noVNC. Il binario Linux del rilascio
# (Master-Organizer-<versione>-linux-x86_64) arriva dal contesto di build, mai da internet.
# Costruzione: rilascia_docker.ps1 (da rust\docker, con il binario gia' in rilascio\).
FROM debian:12-slim
ARG VERSIONE
ENV DEBIAN_FRONTEND=noninteractive
# upgrade: le patch Debian uscite dopo l'immagine base. Node arriva solo come dipendenza di novnc,
# che qui serve file statici e non lo esegue mai: si toglie (superficie e vulnerabilita' in meno).
RUN apt-get update && apt-get upgrade -y && apt-get install -y --no-install-recommends \
        xvfb x11vnc novnc websockify openbox xauth dbus-x11 procps \
        libgl1 libegl1 libgl1-mesa-dri libxkbcommon0 libxkbcommon-x11-0 libx11-6 libxcursor1 libxi6 libxrandr2 \
        xdg-utils fonts-dejavu-core fonts-noto-cjk ghostscript ffmpeg ca-certificates \
    && dpkg --purge --force-depends nodejs libnode108 node-acorn \
    && rm -rf /var/lib/apt/lists/*
# utente normale; le cartelle da lavorare si montano in /dati, i ricordi del programma in /config
RUN useradd -m -u 1000 -s /bin/bash organizer && mkdir -p /dati /config && chown organizer:organizer /dati /config
COPY --chmod=755 Master-Organizer-${VERSIONE}-linux-x86_64 /opt/organizer/organizer
COPY --chmod=644 openbox-rc.xml /etc/xdg/openbox/rc.xml
COPY --chmod=755 avvio.sh /usr/local/bin/avvio.sh
# l'indirizzo senza nome di file apre subito il programma, adattato alla finestra del browser
RUN printf '<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="0;url=vnc.html?autoconnect=1&resize=scale&reconnect=1">' > /usr/share/novnc/index.html \
    && sed -i 's/\r$//' /usr/local/bin/avvio.sh /etc/xdg/openbox/rc.xml
USER organizer
WORKDIR /dati
ENV DISPLAY=:1 ORGANIZER_DATI=/config LIBGL_ALWAYS_SOFTWARE=1 ORGANIZER_DOCKER=1 HOME=/home/organizer
EXPOSE 6080
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD bash -c 'exec 3<>/dev/tcp/127.0.0.1/6080 && pgrep -x organizer >/dev/null'
CMD ["/usr/local/bin/avvio.sh"]
