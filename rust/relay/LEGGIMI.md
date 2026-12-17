# organizer-relay

Il punto d'incontro del Remoto di Organizer quando telefono e PC non sono sulla stessa rete e non
c'e' Tailscale. **Lo ospita chi lo usa**: il progetto non ne gestisce uno.

## Cosa fa e cosa vede

- Il PC si collega al relay in uscita (nessuna porta aperta sul router di casa) e resta in attesa.
- Il telefono si collega al relay e chiede il PC; il relay unisce i due collegamenti e passa i byte.
- Il contenuto e' cifrato da capo a capo fra telefono e PC (Noise IK, chiavi scambiate col QR): il
  relay non lo legge e non lo puo' cambiare. Chi si finge il PC sul relay non supera la stretta di mano.
- Il relay vede gli indirizzi IP dei due lati, gli orari e quanto traffico passa. Non scrive
  registri e non salva niente.

## Avvio

```sh
docker build -t organizer-relay -f relay/Dockerfile .     # dalla cartella rust
docker run -d --name organizer-relay --restart unless-stopped -p 47475:47475 \
  --read-only --cap-drop ALL --security-opt no-new-privileges --pids-limit 512 --memory 128m organizer-relay
```

Oppure il binario: `organizer-relay --ascolta 0.0.0.0:47475`.

Poi in Organizer sul PC: Remoto, campo «Relay», `indirizzo-del-server:47475`.

## Limiti

4 collegamenti in attesa per PC, 1024 in tutto, 256 coppie unite, 30 chiamate al minuto per IP,
un collegamento unito che tace 15 minuti si chiude.
