#!/bin/sh
# Avvia nginx e tiene aggiornato /tmp/conto.txt: quante volte e' stato scaricato un programma,
# tutte le versioni insieme. Sono le righe del registro di questo sito (solo ora e file, nessun
# dato su chi scarica) piu' il totale delle release su GitHub, chiesto una volta l'ora.
registro=/var/conto/scaricati.log
github=/var/conto/github
indirizzo='https://api.github.com/repos/mawlll/master-organizer/releases?per_page=100'

da_github() {
    wget -q -T 10 -O - "$indirizzo" 2>/dev/null | tr ',' '\n' | awk -F'"' '
        /"name" *:/ { nome = $4 }
        /"download_count" *:/ {
            split($0, p, ":")
            if (nome ~ /\.(exe|zip|dmg|AppImage|deb|rpm|gz|apk)$/) somma += p[2] + 0
        }
        END { if (NR > 1) print somma + 0 }'
}

aggiorna() {
    giro=0
    while :; do
        if [ $((giro % 60)) -eq 0 ]; then
            n=$(da_github)
            # senza risposta resta il numero di prima
            [ -n "$n" ] && echo "$n" > "$github"
        fi
        qui=0
        [ -f "$registro" ] && qui=$(wc -l < "$registro")
        fuori=0
        [ -s "$github" ] && fuori=$(cat "$github")
        echo $((qui + fuori)) > /tmp/conto.nuovo && mv /tmp/conto.nuovo /tmp/conto.txt
        # una richiesta vuota al minuto: nginx dimentica gli indirizzi di chi ha mandato una segnalazione
        wget -q -T 5 -O /dev/null --post-data x http://127.0.0.1:8080/segnala 2>/dev/null
        giro=$((giro + 1))
        sleep 60
    done
}

aggiorna &
exec nginx -g 'daemon off;'
