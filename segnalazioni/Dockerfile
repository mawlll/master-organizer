# Il servizio che riceve le segnalazioni dei problemi: solo Python, senza librerie in piu' ne' pip.
FROM python:3.14-alpine
RUN apk upgrade --no-cache && pip uninstall -y pip && mkdir /var/segnalazioni && chown 101:101 /var/segnalazioni
COPY server.py /server.py
USER 101:101
EXPOSE 8080
CMD ["python", "-I", "/server.py"]
