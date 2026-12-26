# organizer-relay

Il punto d'incontro del Remoto di Organizer quando telefono e PC non sono sulla stessa rete e non
c'e' Tailscale. **Lo ospita chi lo usa**: il progetto non ne gestisce uno.

## Cosa fa e cosa vede

- Il PC si collega al relay in uscita (nessuna porta aperta sul router di casa) e resta in attesa.
- Il telefono si collega al relay e chiede il PC; il relay unisce i due collegamenti e passa i byte.
- Il contenuto e' cifrato da capo a capo fra telefono e PC (Noise IK, chiavi scambiate col QR): il
  relay non lo legge e non lo puo' cambiare. Chi si finge il PC sul relay non supera la stretta di mano.
- Il relay, e chi ascolta la rete, vede gli indirizzi IP dei due lati, gli orari, quanto traffico passa, il numero del PC e
  la sua chiave pubblica (sempre gli stessi: il PC si riconosce anche se cambia rete). Non scrive
  registri e non salva niente.

## Avvio

```sh
docker build -t organizer-relay -f relay/Dockerfile .     # dalla cartella rust
docker run -d --name organizer-relay --restart unless-stopped -p 47475:47475 \
  --read-only --cap-drop ALL --security-opt no-new-privileges --pids-limit 1024 --ulimit nofile=8192 --memory 128m organizer-relay
```

Oppure il binario: `organizer-relay --ascolta 0.0.0.0:47475`.

Poi in Organizer sul PC: Remoto, campo «Relay», `indirizzo-del-server:47475`.

## Chi lo puo' usare

Di suo il relay e' aperto: chi ne conosce l'indirizzo ci puo' far passare il traffico dei suoi PC. Per tenerlo solo per
se', in fondo al comando si mette il numero di ogni PC ammesso:

```sh
... organizer-relay --solo 0123456789abcdef0123456789abcdef --solo <numero di un altro PC>
```

Il numero lo scrive `organizer remoto avvia` sul PC, quando un relay e' impostato. Non e' segreto: per entrare il PC deve
dimostrare di avere la sua chiave privata (una prova Noise NK), che non esce mai dal PC.

La prova non dice a quale relay e' stata data: il gestore di un altro relay a cui lo stesso PC si collega, o chi sta in
mezzo sulla rete, puo' girarla a questo e prendere un'attesa al posto del PC. Non legge niente (il contenuto e' cifrato),
ma puo' far mancare delle chiamate e consumare il traffico del giorno. Non usare relay di cui non ti fidi.

I PC con Organizer fino alla 0.29.0 non sanno dare la prova. Senza `--solo` funzionano ancora, ma se si presenta un PC
con la prova per lo stesso numero gli lasciano il posto; con `--solo` restano fuori finche' non si aggiornano.

Chi conosce l'indirizzo del relay e il numero di un PC puo' chiamarlo: non entra e non legge niente, ma chiamando di
continuo da piu' indirizzi IP puo' occupargli le attese, e i telefoni a tratti non passano. La rete di casa e Tailscale
continuano a funzionare.

## Limiti

- Traffico: 100 GB al giorno per ogni PC, nei due versi insieme (chi non da' la prova ha un conto a parte). Si cambia
  con `--gb-al-giorno N` (0 = senza limite). Il giorno si conta da quando il relay e' partito; riavviandolo i conti
  ripartono da zero.
- 4 collegamenti in attesa per PC e 2048 in tutto (Organizer ne tiene 2), 256 coppie unite.
- 32 collegamenti aperti, 120 chiamate e 600 attese al minuto per IP.
- 64 KB da chi chiama finche' il PC non gli risponde.
- Un collegamento unito in cui tacciono tutti e due per 15 minuti si chiude.
