# Sito di Organizer: nginx senza root, file di sola lettura dentro l'immagine.
# Versione nuova del sito o dell'exe = docker compose build (niente volumi).
# mainline 1.31.7: la stable 1.30.6 ha CVE critiche (patch 1.30.7/1.30.8, immagine ufficiale non ancora uscita, 03/12/2026)
FROM nginxinc/nginx-unprivileged:1.31.7-alpine-slim@sha256:a8cb0f33d51fa107c96fd2bd3a71aaf564ec131e9d2bdf8700944f0ed8b170d7
USER root
RUN apk upgrade --no-cache && rm -rf /etc/nginx/conf.d /docker-entrypoint.d /docker-entrypoint.sh /usr/share/nginx/html
COPY nginx/nginx.conf nginx/intestazioni.conf /etc/nginx/
COPY pubblico/ /srv/sito/
COPY --chmod=0755 conta.sh /conta.sh
# il registro dei download sta in un volume: sopravvive a ogni versione nuova del sito
RUN mkdir -p /var/conto && chown 101:101 /var/conto && sed -i 's/\r$//' /conta.sh
RUN chown -R root:root /etc/nginx /srv/sito && chmod -R a+rX,go-w /etc/nginx /srv/sito
USER 101
EXPOSE 8080
ENTRYPOINT []
CMD ["/conta.sh"]
