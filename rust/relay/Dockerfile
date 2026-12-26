# organizer-relay: il punto d'incontro del Remoto, da ospitare da se'.
# Binario statico (musl) in un'immagine vuota: niente shell, niente pacchetti, utente senza privilegi.
#   docker build -t organizer-relay -f relay/Dockerfile .        (dalla cartella rust)
#   docker run -d --name organizer-relay --restart unless-stopped -p 47475:47475 \
#       --read-only --cap-drop ALL --security-opt no-new-privileges --pids-limit 1024 --ulimit nofile=8192 --memory 128m organizer-relay
FROM rust:1.100.1-alpine AS costruzione
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p organizer-relay \
    && cp target/release/organizer-relay /organizer-relay

FROM scratch
COPY --from=costruzione /organizer-relay /organizer-relay
USER 65534:65534
EXPOSE 47475
ENTRYPOINT ["/organizer-relay", "--ascolta", "0.0.0.0:47475"]
