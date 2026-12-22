// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della posta con un server IMAP finto che vive in memoria. Il finto rifiuta ogni comando
//! che scriverebbe sulla casella: se il programma ne mandasse uno il collaudo cade.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use super::imap::{Filo, FiloFinto, Imap, base64, nome_leggibile};
use super::*;
use crate::prova::Prova;

#[derive(Clone)]
struct Cassetta {
    nome: &'static str,
    segni: &'static str,
    validita: u64,
    /// (uid, numero di Gmail, contenuto)
    posta: Vec<(u32, u64, Vec<u8>)>,
}

struct Casella {
    cassette: Vec<Cassetta>,
    password: &'static str,
    capacita: &'static str,
    host: &'static str,
    /// i token d'accesso buoni (login dal browser)
    gettoni: Vec<&'static str>,
    /// uid che il server non sa dare: rifiuta tutto il gruppo
    rovinato: u32,
    /// uid che fa chiudere la connessione al server, ogni volta
    uccide: u32,
    /// uid che fa rifiutare l'elenco (gli altri il server li ha gia' detti)
    illeggibile: u32,
    /// saluti «* BYE» prima di quello buono
    occupato: usize,
    /// cade dopo tanti messaggi dati (0 = mai)
    cade_dopo: usize,
    dati: usize,
    comandi: Vec<String>,
}

struct Server {
    c: Arc<Mutex<Casella>>,
    fuori: Vec<u8>,
    dentro: Vec<u8>,
    aperta: Option<usize>,
    attesa: Option<String>,
    caduto: bool,
}

impl Read for Server {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        // a pezzetti: le risposte arrivano spezzate anche nella vita vera
        let n = self.fuori.len().min(b.len()).min(1000);
        if n == 0 {
            return if self.caduto { Ok(0) } else { Err(io::ErrorKind::TimedOut.into()) };
        }
        b[..n].copy_from_slice(&self.fuori[..n]);
        self.fuori.drain(..n);
        Ok(n)
    }
}

impl Write for Server {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.dentro.extend_from_slice(b);
        while let Some(p) = self.dentro.iter().position(|&x| x == b'\n') {
            let riga: Vec<u8> = self.dentro.drain(..=p).collect();
            self.comando(String::from_utf8_lossy(&riga).trim_end());
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Server {
    fn di(&mut self, s: &str) {
        self.fuori.extend_from_slice(s.as_bytes());
        self.fuori.extend_from_slice(b"\r\n");
    }

    fn comando(&mut self, riga: &str) {
        let c = self.c.clone();
        let mut c = c.lock().unwrap();
        if let Some(segno) = self.attesa.take_if(|s| s.starts_with('X')) {
            // come Google e Microsoft: il motivo del rifiuto in un secondo «+», poi una riga vuota
            let giusta = |g: &&str| ["anna", "mario"].iter().any(|chi| riga == base64(format!("user={chi}@esempio.it\x01auth=Bearer {g}\x01\x01").as_bytes()));
            if riga.is_empty() {
                return self.di(&format!("{} NO [AUTHENTICATIONFAILED] Invalid credentials acc-male", &segno[1..]));
            }
            if c.gettoni.iter().any(giusta) {
                return self.di(&format!("{} OK dentro", &segno[1..]));
            }
            self.attesa = Some(segno);
            return self.di("+ eyJzdGF0dXMiOiI0MDAifQ==");
        }
        if let Some(segno) = self.attesa.take() {
            let giusta = base64(format!("\0anna@esempio.it\0{}", c.password).as_bytes());
            let esito = if riga == giusta { "OK dentro".to_string() } else { format!("NO [AUTHENTICATIONFAILED] sbagliata {}", c.password) };
            return self.di(&format!("{segno} {esito}"));
        }
        let (segno, resto) = riga.split_once(' ').unwrap();
        c.comandi.push(resto.to_string());
        let verbo = resto.split(' ').next().unwrap();
        match verbo {
            "CAPABILITY" => self.di(&format!("* CAPABILITY IMAP4rev1 {}", c.capacita)),
            "AUTHENTICATE" => {
                self.attesa = Some(if resto.ends_with("XOAUTH2") { format!("X{segno}") } else { segno.to_string() });
                return self.di("+ ");
            }
            "LOGIN" => {
                if resto != format!(r#"LOGIN "anna@esempio.it" "{}""#, c.password.replace('\\', "\\\\").replace('"', "\\\"")) {
                    return self.di(&format!("{segno} NO no"));
                }
            }
            "LIST" => {
                for k in &c.cassette {
                    self.di(&format!("* LIST ({}) \"/\" \"{}\"", k.segni, k.nome));
                }
            }
            "EXAMINE" => {
                let nome = resto.trim_start_matches("EXAMINE ").trim_matches('"');
                let Some(n) = c.cassette.iter().position(|k| k.nome == nome) else { return self.di(&format!("{segno} NO non c'e'")) };
                self.aperta = Some(n);
                self.di("* FLAGS (\\Seen \\Deleted)");
                self.di(&format!("* {} EXISTS", c.cassette[n].posta.len()));
                self.di(&format!("* OK [UIDVALIDITY {}] (parentesi aperta", c.cassette[n].validita));
            }
            "FETCH" => {
                for (i, (uid, gm, m)) in c.cassette[self.aperta.unwrap()].posta.iter().enumerate() {
                    if *uid == c.illeggibile {
                        continue;
                    }
                    let g = if resto.contains("X-GM-MSGID") { format!(" X-GM-MSGID {gm}") } else { String::new() };
                    self.di(&format!("* {} FETCH (UID {uid} RFC822.SIZE {} INTERNALDATE \" 5-Jan-2024 10:20:30 +0100\"{g})", i + 1, m.len()));
                }
                if c.illeggibile > 0 {
                    return self.di(&format!("{segno} NO Some messages could not be FETCHed"));
                }
            }
            "UID" if resto == "UID SEARCH ALL" => {
                let tutti: Vec<String> = c.cassette[self.aperta.unwrap()].posta.iter().map(|(u, ..)| u.to_string()).collect();
                self.di(&format!("* SEARCH {}", tutti.join(" ")));
            }
            "UID" => {
                assert!(resto.starts_with("UID FETCH ") && resto.ends_with(" (UID BODY.PEEK[])"), "{resto}");
                let chiesti: Vec<u32> = resto.split(' ').nth(2).unwrap().split(',').map(|n| n.parse().unwrap()).collect();
                let rovinato = chiesti.contains(&c.rovinato);
                for (i, (uid, _, m)) in c.cassette[self.aperta.unwrap()].posta.clone().iter().enumerate() {
                    if !chiesti.contains(uid) || *uid == c.rovinato {
                        continue;
                    }
                    if *uid == c.uccide {
                        self.di("* BYE Internal error");
                        self.caduto = true;
                        return;
                    }
                    if c.cade_dopo > 0 && c.dati == c.cade_dopo {
                        // cade in mezzo a un messaggio
                        c.cade_dopo = 0;
                        self.di(&format!("* {} FETCH (UID {uid} BODY[] {{{}}}", i + 1, m.len()));
                        self.fuori.extend_from_slice(&m[..m.len() / 2]);
                        self.caduto = true;
                        return;
                    }
                    c.dati += 1;
                    self.di(&format!("* {} FETCH (UID {uid} BODY[] {{{}}}", i + 1, m.len()));
                    self.fuori.extend_from_slice(m);
                    self.di(")");
                }
                if rovinato {
                    return self.di(&format!("{segno} NO messaggio rovinato"));
                }
            }
            "LOGOUT" => self.di("* BYE ciao"),
            _ => panic!("comando non di sola lettura: {resto}"),
        }
        self.di(&format!("{segno} OK fatto"));
    }
}

fn casella(p: &Prova, cassette: Vec<Cassetta>) -> Arc<Mutex<Casella>> {
    let c = Arc::new(Mutex::new(Casella {
        cassette,
        password: r#"se"gr\eta"#,
        capacita: "AUTH=PLAIN X-GM-EXT-1",
        host: "imap.esempio.it",
        gettoni: Vec::new(),
        rovinato: 0,
        uccide: 0,
        illeggibile: 0,
        occupato: 0,
        cade_dopo: 0,
        dati: 0,
        comandi: Vec::new(),
    }));
    let c2 = c.clone();
    let finto: FiloFinto = Arc::new(move |host: &str, porta: u16| {
        assert_eq!((host, porta), (c2.lock().unwrap().host, 993));
        let mut s = Server { c: c2.clone(), fuori: Vec::new(), dentro: Vec::new(), aperta: None, attesa: None, caduto: false };
        if c2.lock().unwrap().occupato > 0 {
            c2.lock().unwrap().occupato -= 1;
            s.di("* BYE Too many connections");
            s.caduto = true;
            return Ok(Box::new(s) as Box<dyn Filo>);
        }
        s.di("* OK pronto (ip 203.0.113.9");
        Ok(Box::new(s) as Box<dyn Filo>)
    });
    p.innesta("posta.filo", finto);
    let attesa: super::super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", attesa);
    c
}

fn collegata(p: &Prova) -> (Account, PathBuf) {
    let copie = p.t.join("copie").display().to_string();
    super::super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    let a = collega("anna@esempio.it", "imap.esempio.it", r#"se"gr\eta"#, &Ferma::nuovo()).unwrap();
    let dove = cartella_account(&a).unwrap();
    (a, dove)
}

fn semplice(oggetto: &str, testo: &str) -> Vec<u8> {
    format!("From: Mario Rossi <mario@esempio.it>\r\nTo: anna@esempio.it\r\nSubject: {oggetto}\r\nDate: Tue, 02 Jan 2024 09:08:07 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{testo}\r\n").into_bytes()
}

fn cassetta(nome: &'static str, posta: Vec<(u32, u64, Vec<u8>)>) -> Cassetta {
    Cassetta { nome, segni: "\\HasNoChildren", validita: 7, posta }
}

fn copia_di(a: &Account) -> EsitoPosta {
    copia(&a.id, &Ferma::nuovo(), &|_| {}).unwrap()
}

/// Le cartelle dei messaggi dentro una cartella della copia.
fn dentro_a(p: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(p).unwrap().flatten().filter(|e| e.path().join("mail.eml").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

const COMPLETO: &str = "From: =?utf-8?Q?Societ=C3=A0_Verdi?= <info@verdi.example>\r\n\
To: Anna <anna@esempio.it>, Luca <luca@esempio.it>\r\n\
Subject: =?utf-8?B?UHJldmVudGl2byDigJQg4oKs?= 100\r\n\
Date: Fri, 15 Mar 2024 12:00:00 +0100\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"X\"\r\n\r\n\
--X\r\nContent-Type: multipart/related; boundary=\"Y\"\r\n\r\n\
--Y\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>Ciao \"Anna\" <script>alert(1)</script><img src=\"cid:logo@verdi\"><img src=\"https://spia.example/x.gif\"></p>\r\n\
--Y\r\nContent-Type: image/png; name=logo.png\r\nContent-ID: <logo@verdi>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n\
--Y--\r\n\
--X\r\nContent-Type: text/csv; charset=iso-8859-1; name=\"listino.csv\"\r\nContent-Disposition: attachment; filename=\"listino.csv\"\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCaff=E8;1\r\n\
--X\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"../../../fuori\u{202e}fdp.exe\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n\
--X\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"LISTINO.csv\"\r\n\r\nx\r\n\
--X--\r\n";

#[test]
fn la_casella_intera_diventa_cartelle() {
    let p = Prova::nuova();
    let c = casella(
        &p,
        vec![
            cassetta("INBOX", vec![(3, 30, COMPLETO.as_bytes().to_vec()), (5, 50, semplice("Ciao", "come va? <b>")), (6, 60, semplice("Ciao", "altra"))]),
            cassetta("Lavoro/2024 &AOg-", vec![(1, 70, semplice("Re: a/b:c*?", "x"))]),
            cassetta("Vuota", vec![]),
        ],
    );
    let (a, dove) = collegata(&p);
    assert_eq!((a.servizio, a.nome.as_str(), a.indirizzo.as_str()), (Servizio::Posta, "anna@esempio.it", "imap.esempio.it"));
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia, e.allegati, e.mancanti, e.errori), (4, 0, 4, 0, 0), "{e:?}");
    assert!(e.saltate.is_empty());

    let posta = dentro_a(&dove.join("INBOX"));
    assert_eq!(posta.len(), 3, "{posta:?}");
    assert!(posta.iter().any(|n| n.ends_with("Mario Rossi - Ciao")) && posta.iter().any(|n| n.ends_with("Mario Rossi - Ciao (2)")), "{posta:?}");
    let ricco = dove.join("INBOX").join(posta.iter().find(|n| n.contains("Società Verdi - Preventivo — € 100")).unwrap());
    assert_eq!(fs::read(ricco.join("mail.eml")).unwrap(), COMPLETO.as_bytes(), "il file completo e' identico");
    // gli allegati: byte giusti (il CSV resta nella sua codifica), nomi senza trucchi, niente fuori
    assert_eq!(fs::read(ricco.join("allegati/listino.csv")).unwrap(), b"Caff\xE8;1");
    assert_eq!(fs::read(ricco.join("allegati/LISTINO (2).csv")).unwrap(), b"x");
    assert_eq!(fs::read(ricco.join("allegati/logo.png")).unwrap(), b"\x89PNG\r\n\x1a\n");
    let nomi: Vec<String> = fs::read_dir(ricco.join("allegati")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(nomi.len(), 4, "{nomi:?}");
    assert!(nomi.iter().any(|n| n.ends_with("fuorifdp.exe")) && nomi.iter().all(|n| !n.contains('\u{202e}')), "{nomi:?}");
    assert!(!p.t.join("fuorifdp.exe").exists());
    #[cfg(windows)]
    assert!(fs::read_to_string(format!("{}:Zone.Identifier", ricco.join("allegati/listino.csv").display())).unwrap().contains("ZoneId=3"));

    // la pagina: niente script fuori dal riquadro chiuso, immagine interna al suo posto
    let h = fs::read_to_string(ricco.join("mail.html")).unwrap();
    assert!(h.contains("default-src 'none'") && h.contains("<iframe sandbox=\"allow-popups allow-popups-to-escape-sandbox\""), "{h}");
    assert!(!h.contains("<script") && !h.contains("&lt;script") && !h.contains("alert(1)"));
    assert!(h.contains("data:image/png;base64,iVBORw0KGgo=") && !h.contains("cid:logo"));
    assert!(h.contains("Società Verdi &lt;info@verdi.example&gt;") && h.contains("allegati/listino.csv"));
    let s = fs::read_to_string(dove.join("INBOX").join(posta.iter().find(|n| n.ends_with("- Ciao")).unwrap()).join("mail.html")).unwrap();
    assert!(s.contains("<pre class=\"corpo\">come va? &lt;b&gt;") && !s.contains("<iframe"));

    // cartelle dentro cartelle, nome tradotto dal codice del server, caratteri vietati tolti
    let sotto = dentro_a(&dove.join("Lavoro/2024 è"));
    assert_eq!(sotto.len(), 1);
    assert!(sotto[0].ends_with("Re - a-b -c"), "{sotto:?}");
    let indice = fs::read_to_string(dove.join("indice.html")).unwrap();
    assert!(indice.contains("Lavoro/2024%20%C3%A8/indice.html") && indice.contains("INBOX/indice.html"), "{indice}");
    let inbox = fs::read_to_string(dove.join("INBOX/indice.html")).unwrap();
    assert!(inbox.find("Preventivo").unwrap() < inbox.find("Ciao").unwrap(), "prima il piu' nuovo");

    // niente resti; la password non e' in nessun file della copia ne' nelle impostazioni
    assert!(fs::read_dir(dove.join(".organizer")).unwrap().flatten().all(|e| e.file_name() == "messaggi.jsonl"));
    assert!(!fs::read_to_string(super::super::cartella().join("servizi.json")).unwrap().contains("gr"));
    assert!(c.lock().unwrap().comandi.iter().all(|r| !r.contains("eta\"")));

    // seconda copia: niente da scaricare
    c.lock().unwrap().dati = 0;
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia), (0, 4));
    assert_eq!(c.lock().unwrap().dati, 0);
    // arriva un messaggio e uno se ne va dal server: si prende il nuovo, il vecchio resta
    {
        let mut c = c.lock().unwrap();
        c.cassette[0].posta.remove(1);
        c.cassette[0].posta.push((9, 90, semplice("Nuovo", "n")));
    }
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia), (1, 3));
    assert_eq!(dentro_a(&dove.join("INBOX")).len(), 4);
}

#[test]
fn se_la_rete_cade_riprende_senza_doppioni() {
    let p = Prova::nuova();
    let posta = (1..=60).map(|n| (n, u64::from(n), semplice(&format!("n{n}"), &"riga ".repeat(400)))).collect();
    let c = casella(&p, vec![cassetta("INBOX", posta)]);
    let (a, dove) = collegata(&p);
    c.lock().unwrap().cade_dopo = 31;
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia, e.mancanti), (60, 0, 0));
    assert_eq!(c.lock().unwrap().dati, 60, "nessuno scaricato due volte");
    assert_eq!(dentro_a(&dove.join("INBOX")).len(), 60);
}

#[test]
fn fermata_a_meta_riprende_la_volta_dopo() {
    let p = Prova::nuova();
    let posta = (1..=60).map(|n| (n, 0, semplice(&format!("n{n}"), "x"))).collect();
    casella(&p, vec![cassetta("INBOX", posta)]);
    let (a, dove) = collegata(&p);
    let ferma = Ferma::nuovo();
    let f2 = ferma.clone();
    let lento: super::super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", lento);
    let r = copia(&a.id, &ferma, &move |s| {
        if s.starts_with("Copio") {
            f2.ferma();
        }
    });
    // i testi arrivano al piu' cinque volte al secondo: puo' anche finire prima
    if let Err(e) = r {
        assert!(matches!(e, Errore::Annullato), "{e}");
        assert!(dove.join("indice.html").is_file(), "quello che c'e' si sfoglia");
    }
    copia_di(&a);
    assert_eq!(dentro_a(&dove.join("INBOX")).len(), 60);
    // una riga del registro rimasta a meta' (corrente saltata) non blocca niente
    let f = dove.join(".organizer/messaggi.jsonl");
    let mut testo = fs::read(&f).unwrap();
    testo.truncate(testo.len() - 5);
    fs::write(&f, testo).unwrap();
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia), (1, 59));
    assert_eq!(copia_di(&a).nuovi, 0);
}

#[test]
fn tutti_i_messaggi_di_gmail_non_raddoppia() {
    let p = Prova::nuova();
    let (uno, due) = (semplice("uno", "1"), semplice("due", "2"));
    let mut tutti = cassetta("[Gmail]/Tutti", vec![(1, 11, uno.clone()), (2, 22, due.clone())]);
    tutti.segni = "\\HasNoChildren \\All";
    let c = casella(&p, vec![tutti, cassetta("INBOX", vec![(1, 11, uno)])]);
    let (a, dove) = collegata(&p);
    let e = copia_di(&a);
    assert_eq!((e.nuovi, c.lock().unwrap().dati), (2, 2), "quello archiviato si prende, il doppione no");
    assert_eq!((dentro_a(&dove.join("INBOX")).len(), dentro_a(&dove.join("[Gmail]/Tutti")).len()), (1, 1));
    assert_eq!(copia_di(&a).nuovi, 0);
}

#[test]
fn senza_i_numeri_di_gmail_si_riconosce_dal_contenuto() {
    let p = Prova::nuova();
    let (uno, due) = (semplice("uno", "1"), semplice("due", "2"));
    let mut tutti = cassetta("Tutti", vec![(1, 0, uno.clone()), (2, 0, due)]);
    tutti.segni = "\\All";
    let c = casella(&p, vec![tutti, cassetta("INBOX", vec![(1, 0, uno)])]);
    c.lock().unwrap().capacita = "";
    let (a, _) = collegata(&p);
    assert_eq!(copia_di(&a).nuovi, 2);
    assert_eq!(copia_di(&a).nuovi, 0);
}

#[test]
fn cartella_rinumerata_e_messaggio_tolto_a_mano() {
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("uno", "1")), (2, 0, semplice("due", "2"))])]);
    let (a, dove) = collegata(&p);
    assert_eq!(copia_di(&a).nuovi, 2);
    {
        let mut c = c.lock().unwrap();
        c.cassette[0].validita = 8;
        c.cassette[0].posta[0].0 = 101;
        c.cassette[0].posta[1].0 = 102;
    }
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.gia), (0, 2), "stessi messaggi con numeri nuovi: niente doppioni");
    assert_eq!(dentro_a(&dove.join("INBOX")).len(), 2);
    let via = dove.join("INBOX").join(&dentro_a(&dove.join("INBOX"))[0]);
    fs::remove_dir_all(&via).unwrap();
    assert_eq!(copia_di(&a).nuovi, 1, "tolto dalla copia: si riprende");
    assert!(via.is_dir());
}

#[test]
fn un_messaggio_rovinato_non_ferma_gli_altri() {
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", (1..=10).map(|n| (n, 0, semplice(&format!("n{n}"), "x"))).collect())]);
    c.lock().unwrap().rovinato = 4;
    let (a, _) = collegata(&p);
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.mancanti), (9, 1));
    let s = riassunto("anna", &e);
    assert!(s.contains("non dati dal server: 1"), "{s}");
}

/// Il server chiude la connessione ogni volta che si chiede un certo messaggio: si salta lui, non
/// tutto quello che viene dopo.
#[test]
fn chi_fa_cadere_il_server_si_salta() {
    let p = Prova::nuova();
    let posta = |da: u32| (da..da + 40).map(|n| (n, 0, semplice(&format!("n{n}"), "x"))).collect::<Vec<_>>();
    let c = casella(&p, vec![cassetta("INBOX", posta(1)), cassetta("Lavoro", posta(101))]);
    c.lock().unwrap().uccide = 30;
    let (a, dove) = collegata(&p);
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.mancanti), (79, 1), "{e:?}");
    assert_eq!((dentro_a(&dove.join("INBOX")).len(), dentro_a(&dove.join("Lavoro")).len()), (39, 40));
    // resta scritto che manca qualcosa, e anche che la copia c'e' stata
    let q = account_di(&a.id, Servizio::Posta).unwrap();
    assert!(q.ultima_ok > 0 && q.errore.contains("messaggi non copiati 1"), "{q:?}");
    assert!(fs::read_to_string(dove.join("indice.html")).unwrap().contains("non dati dal server: 1"));
    // guarito il server, si prende anche quello
    c.lock().unwrap().uccide = 0;
    assert_eq!(copia_di(&a).nuovi, 1);
    assert_eq!(account_di(&a.id, Servizio::Posta).unwrap().errore, "");
}

#[test]
fn elenco_rifiutato_per_un_messaggio_e_server_occupato() {
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", (1..=10).map(|n| (n, 0, semplice(&format!("n{n}"), "x"))).collect())]);
    let (a, _) = collegata(&p);
    c.lock().unwrap().illeggibile = 4;
    c.lock().unwrap().occupato = 2;
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.mancanti, e.saltate.len()), (10, 0, 0), "il quarto si trova con la ricerca: {e:?}");
}

#[test]
fn nomi_uguali_senza_maiuscole_e_nomi_nostri() {
    let p = Prova::nuova();
    let k = |nome, n: u32| cassetta(nome, vec![(1, 0, semplice(&format!("solo {n}"), "x"))]);
    casella(&p, vec![k("Lavoro", 1), k("lavoro", 2), k("indice.html", 3), k(".organizer", 4)]);
    let (a, dove) = collegata(&p);
    assert_eq!(copia_di(&a).nuovi, 4);
    assert!(fs::read_to_string(dove.join("Lavoro/indice.html")).unwrap().contains("solo 1"));
    assert!(fs::read_to_string(dove.join("lavoro (2)/indice.html")).unwrap().contains("solo 2"));
    assert!(fs::read_to_string(dove.join("indice.html")).unwrap().contains("lavoro (2)"));
    assert_eq!((copia_di(&a).nuovi, copia_di(&a).gia), (0, 4), "la volta dopo ognuno ritrova la sua");
}

#[test]
fn mail_eml_sparito_si_rimette_al_suo_posto() {
    let p = Prova::nuova();
    casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("uno", "1")), (2, 0, semplice("due", "2"))])]);
    let (a, dove) = collegata(&p);
    copia_di(&a);
    let q = dove.join("INBOX");
    let nomi = dentro_a(&q);
    fs::remove_file(q.join(&nomi[0]).join("mail.eml")).unwrap(); // l'antivirus
    fs::write(q.join(&nomi[1]).join("mail.eml"), b"").unwrap(); // la corrente
    assert_eq!(copia_di(&a).nuovi, 2);
    assert_eq!(dentro_a(&q), nomi, "nessuna cartella in piu'");
    assert!(nomi.iter().all(|n| fs::metadata(q.join(n).join("mail.eml")).unwrap().len() > 50));
    assert_eq!(copia_di(&a).nuovi, 0);
}

#[test]
fn una_copia_sola_per_volta() {
    let p = Prova::nuova();
    casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("uno", "1"))])]);
    let (a, _) = collegata(&p);
    let nome = format!("posta_{}.lock", crate::spotify::impronta(&a.id));
    let altro = crate::backup::Blocco::prendi_nome(&super::super::cartella(), &nome).unwrap().unwrap();
    assert!(copia(&a.id, &Ferma::nuovo(), &|_| {}).unwrap_err().to_string().contains("già in corso"));
    drop(altro);
    assert_eq!(copia_di(&a).nuovi, 1);
}

#[test]
fn posto_contato_anche_per_i_messaggi_archiviati() {
    let p = Prova::nuova();
    let mut tutti = cassetta("[Gmail]/Tutti", vec![(1, 11, semplice("uno", "1")), (2, 22, semplice("due", &"x".repeat(3_000_000)))]);
    tutti.segni = "\\All";
    let c = casella(&p, vec![tutti, cassetta("INBOX", vec![(1, 11, semplice("uno", "1"))])]);
    let (a, _) = collegata(&p);
    p.innesta("archivi.spazio_libero", MARGINE + 2_000_000);
    let e = copia(&a.id, &Ferma::nuovo(), &|_| {}).unwrap_err().to_string();
    assert!(e.contains("Non c'è posto"), "{e}");
    assert_eq!(c.lock().unwrap().dati, 0);
}

#[test]
fn nomi_lunghi_e_porta_nuova() {
    let p = Prova::nuova();
    let giapponese = "請".repeat(90);
    let m = format!("From: {0} <a@b.it>\r\nSubject: {0}\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n--X\r\nContent-Type: text/plain\r\n\r\nciao\r\n--X\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"{0}.pdf\"\r\n\r\nx\r\n--X--\r\n", giapponese);
    casella(&p, vec![cassetta("Uno abbastanza lungo da dare fastidio/Due abbastanza lungo da dare fastidio/Tre abbastanza lungo", vec![(1, 0, m.into_bytes())])]);
    let (a, dove) = collegata(&p);
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.allegati, e.errori), (1, 1, 0), "{e:?}");
    // il tetto di 259 e' di Windows. Oltre 184 caratteri di sola cartella valgono le misure minime
    // dei nomi (40 il messaggio, 24 l'allegato): il file si scrive lo stesso, ma il percorso e' piu' lungo
    let tetto = 259.max(lungo(&dove) + 97 + 75);
    let mut pila = vec![dove.clone()];
    while let Some(d) = pila.pop() {
        for v in fs::read_dir(&d).unwrap().flatten() {
            assert!(v.file_name().to_string_lossy().len() <= 220, "{:?}", v.file_name());
            assert!(lungo(&v.path()) <= tetto, "{} con base {}", lungo(&v.path()), lungo(&dove));
            if v.path().is_dir() {
                pila.push(v.path());
            }
        }
    }
    // stesso server con la porta nuova: si aggiorna, non resta quella vecchia
    metti_account(Account { indirizzo: "imap.esempio.it:9993".into(), ..a.clone() }).unwrap();
    assert_eq!(account_di(&a.id, Servizio::Posta).unwrap().indirizzo, "imap.esempio.it:9993");
}

/// Per il disco del Mac «è» in un carattere e «e» piu' accento sono lo stesso nome: niente allegati
/// uno sopra l'altro, niente cartelle mischiate.
#[test]
fn accenti_scritti_in_due_modi_restano_due_file() {
    let p = Prova::nuova();
    let mut m = String::from("From: a@b.it\r\nSubject: accenti\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n");
    for (nome, dentro) in [("perch\u{e9}.txt", "uno"), ("perche\u{301}.txt", "due"), ("PERCHE\u{301}.txt", "tre")] {
        m += &format!("--X\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{nome}\"\r\n\r\n{dentro}\r\n");
    }
    m += "--X--\r\n";
    casella(&p, vec![cassetta("Perch&AOk-", vec![(1, 0, m.into_bytes())]), cassetta("Perche&AwE-", vec![(1, 0, semplice("altra", "x"))])]);
    let (a, dove) = collegata(&p);
    let e = copia_di(&a);
    assert_eq!((e.nuovi, e.allegati, e.mancanti, e.errori), (2, 3, 0, 0), "{e:?}");
    let cartelle: Vec<PathBuf> = fs::read_dir(&dove).unwrap().flatten().map(|v| v.path()).filter(|v| v.file_name().unwrap().to_string_lossy().starts_with("Perch")).collect();
    assert_eq!(cartelle.len(), 2, "{cartelle:?}");
    let mut letti = Vec::new();
    for c in &cartelle {
        assert_eq!(dentro_a(c).len(), 1, "{c:?}");
        if let Ok(v) = fs::read_dir(c.join(&dentro_a(c)[0]).join("allegati")) {
            letti.extend(v.flatten().map(|v| fs::read_to_string(v.path()).unwrap()));
        }
    }
    letti.sort();
    assert_eq!(letti, ["due", "tre", "uno"]);
    // una seconda copia riconosce le stesse cartelle
    assert_eq!(copia_di(&a).nuovi, 0);
    assert_eq!(uguale("perch\u{e9}"), uguale("PERCHE\u{301}"));
    // e comunque un file che c'e' gia' non si copre mai
    let f = p.t.join("gia");
    scrivi_nuovo(&f, b"primo").unwrap();
    assert_eq!(scrivi_nuovo(&f, b"secondo").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&f).unwrap(), b"primo");
}

#[test]
fn posta_certificata_e_inoltri_si_leggono() {
    let _p = Prova::nuova();
    let m = "From: posta-certificata@pec.example\r\nSubject: POSTA CERTIFICATA: Fattura\r\nContent-Type: multipart/mixed; boundary=A\r\n\r\n\
--A\r\nContent-Type: text/plain\r\n\r\nMessaggio di posta certificata\r\n\
--A\r\nContent-Type: message/rfc822; name=postacert.eml\r\nContent-Disposition: attachment; filename=postacert.eml\r\n\r\n\
From: Studio Verdi <studio@verdi.example>\r\nSubject: Fattura 12\r\nContent-Type: multipart/mixed; boundary=B\r\n\r\n\
--B\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Si allega la <b>fattura</b>\r\n\
--B\r\nContent-Type: application/pdf; name=fattura.pdf\r\nContent-Disposition: attachment; filename=fattura.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--B--\r\n\
--A--\r\n";
    let l = messaggio::leggi(m.as_bytes(), 5);
    let nomi: Vec<&str> = l.allegati.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(nomi, ["postacert.eml", "fattura.pdf"]);
    assert_eq!(l.allegati[1].1, b"%PDF-");
    assert_eq!((l.interni.len(), l.interni[0].oggetto.as_str(), l.interni[0].da.as_str()), (1, "Fattura 12", "Studio Verdi <studio@verdi.example>"));
    let h = messaggio::in_html(&l, "allegati");
    assert!(h.contains("Messaggio di posta certificata") && h.contains("Messaggio contenuto: Fattura 12") && h.contains("&lt;b&gt;fattura&lt;/b&gt;"), "{h}");
    assert!(messaggio::in_testo(&l).contains("Si allega la"));
}

#[test]
fn la_pagina_non_chiama_nessuno() {
    let _p = Prova::nuova();
    let m = "Subject: x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><link rel=preconnect href=https://spia.example><meta http-equiv=refresh content='0;url=https://spia.example'>\
<base href=https://spia.example><style>p{color:red}</style></head><body><p style='margin:3px' bgcolor=red>ciao</p>\
<a href='file://203.0.113.5/x'>a</a><a href='allegati/finto.html'>b</a><a href='\\\\203.0.113.5\\x'>c</a><a href='//203.0.113.5/x'>d</a><a href='data:text/html,x'>e</a><a href='https://buono.example/'>f</a>\
<iframe src=https://spia.example></iframe><form action=https://spia.example><input></form><script>x</script></body></html>";
    let h = messaggio::leggi(m.as_bytes(), 5).html;
    for via in ["spia.example", "203.0.113.5", "finto.html", "data:", "<script", "<form", "<iframe", "<link", "<meta", "<base"] {
        assert!(!h.contains(via), "{via}: {h}");
    }
    assert!(h.contains("https://buono.example/") && h.contains("p{color:red}") && h.contains("margin:3px") && h.contains("bgcolor"), "{h}");
}

/// La stessa immagine chiamata migliaia di volte, tag senza fine: tempo e memoria col loro tetto.
#[test]
fn messaggi_fatti_per_esplodere() {
    let _p = Prova::nuova();
    let uno = |html: &str| {
        let m = format!("Subject: x\r\nContent-Type: multipart/related; boundary=X\r\n\r\n--X\r\nContent-Type: text/html\r\n\r\n{html}\r\n--X\r\nContent-Type: image/png\r\nContent-ID: <a>\r\n\r\n{}\r\n--X--\r\n", "p".repeat(1_000_000));
        let inizio = Instant::now();
        let l = messaggio::leggi(m.as_bytes(), 5);
        assert!(l.html.len() < 70 * 1024 * 1024, "{}", l.html.len());
        assert!(inizio.elapsed() < Duration::from_secs(20), "{:?}", inizio.elapsed());
        l
    };
    assert!(uno(&"<img src=\"cid:a\">".repeat(20_000)).html.contains("data:image/png"));
    uno(&"cid:a ".repeat(100_000));
    for ostile in ["<div>".repeat(200_000), "<ul><li>".repeat(100_000), "<div>".repeat(30_000) + "<selectedcontent>"] {
        let l = uno(&(ostile + "si legge lo stesso"));
        assert!(l.html.is_empty() && l.testo.contains("si legge lo stesso"));
    }
    // aperti dentro un paragrafo: ognuno rinasce in tutti i paragrafi dopo
    let aperti: String = (0..3000).map(|n| format!("<font color={n}>")).collect();
    assert!(uno(&format!("<p>{aperti}</p>{}", "<p>x</p>".repeat(100_000))).html.is_empty());
    uno(&(0..300_000).map(|n| format!("<b id={n}>")).collect::<String>());
    uno(&"<span>".repeat(300_000));
    // una pagina vera e grande resta una pagina
    let riga = "<tr><td class=a><table><tr><td><p><font color=red><b>voce</b></font></p></td></tr></table></td></tr>";
    assert!(uno(&format!("<div><div><div><table>{}</table></div></div></div>", riga.repeat(20_000))).html.contains("voce"));
    uno(&"<b><p>".repeat(20_000));
    uno(&"<table><tr><td>".repeat(50_000));
    // messaggi dentro messaggi dentro messaggi
    let mut m = "Subject: fondo\r\n\r\nx".to_string();
    for n in 0..60 {
        m = format!("Subject: {n}\r\nContent-Type: message/rfc822\r\n\r\n{m}");
    }
    assert!(messaggio::leggi(m.as_bytes(), 5).interni.len() <= 50);
}

#[test]
fn codifiche_non_dichiarate_e_winmail() {
    let _p = Prova::nuova();
    let uno = |testa: &str, corpo: &[u8]| messaggio::leggi(&[format!("Subject: x\r\n{testa}\r\n\r\n").as_bytes(), corpo].concat(), 5);
    assert_eq!(uno("Content-Type: text/plain", b"perch\xe9 la societ\xe0").testo.trim(), "perché la società");
    assert_eq!(uno("Content-Type: text/plain; charset=utf-8", "perché 請 \u{e8}".as_bytes()).testo.trim(), "perché 請 è");
    assert_eq!(uno("Content-Type: text/plain; charset=iso-8859-2", b"\xb1").testo.trim(), "ą");
    let russo = uno("Content-Type: text/html", b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\"></head><body>\xcf\xf0\xe8\xe2\xe5\xf2</body></html>");
    assert!(russo.html.contains("Привет") && russo.testo.contains("Привет"), "{russo:?}");
    let l = messaggio::leggi(b"From: Societ\xe0 <a@b.it>\r\nSubject: Perch\xe9\r\nContent-Type: application/pdf; name=\"citt\xe0.pdf\"\r\n\r\nx", 5);
    assert_eq!((l.oggetto.as_str(), l.da.as_str(), l.allegati[0].0.as_str()), ("Perché", "Società <a@b.it>", "città.pdf"));

    let voce = |codice: u32, dati: &[u8]| [&[2u8][..], &codice.to_le_bytes(), &u32::try_from(dati.len()).unwrap().to_le_bytes(), dati, &[0, 0]].concat();
    let w = [&0x223E_9F78u32.to_le_bytes()[..], &[1, 0], &voce(0x0006_9002, &[0; 14]), &voce(0x0001_8010, b"contratto.docx\0"), &voce(0x0006_800F, b"dentro")].concat();
    let m = format!("Subject: x\r\nContent-Type: application/ms-tnef; name=winmail.dat\r\nContent-Transfer-Encoding: base64\r\n\r\n{}", base64(&w));
    let l = messaggio::leggi(m.as_bytes(), 5);
    assert_eq!(l.allegati.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["winmail.dat", "contratto.docx"]);
    assert_eq!(l.allegati[1].1, b"dentro");
    let tagliato = messaggio::leggi(&m.as_bytes()[..m.len() - 12], 5);
    assert_eq!(tagliato.allegati[0].0, "winmail.dat");
}

#[test]
fn accesso_rifiutato_senza_password_nel_messaggio() {
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![])]);
    let e = collega("anna@esempio.it", "imap.esempio.it", "sbagliata", &Ferma::nuovo()).unwrap_err().to_string();
    assert!(e.contains("ha rifiutato l'accesso") && !e.contains("203.0.113.9"), "{e}");
    assert!(super::super::carica().unwrap().account.is_empty());
    // il server ripete la password: non deve uscire
    c.lock().unwrap().password = "altra";
    let e = collega("anna@esempio.it", "imap.esempio.it", "altr", &Ferma::nuovo()).unwrap_err().to_string();
    assert!(!e.contains("altr"), "{e}");
    // …nemmeno in base64, protetta o tagliata a meta'
    struct Eco(Vec<u8>, String, usize);
    impl Read for Eco {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(b.len());
            b[..n].copy_from_slice(&self.0[..n]);
            self.0.drain(..n);
            Ok(n)
        }
    }
    impl Write for Eco {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let s = String::from_utf8_lossy(b).trim_end().to_string();
            let segno = s.split(' ').next().unwrap().to_string();
            if s.contains("CAPABILITY") {
                self.0.extend(format!("* CAPABILITY {}\r\n{segno} OK\r\n", self.1).bytes());
            } else if s.contains("AUTHENTICATE") {
                self.0.extend(b"+ \r\n");
            } else {
                self.0.extend(format!("O2 NO {} comando ignoto: {s}\r\n", "x".repeat(self.2)).bytes());
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let segreta = r#"Zq7"kW9\vB3xT5"#;
    for (capacita, prima) in [("AUTH=PLAIN", 5), ("", 5), ("", 150), ("AUTH=PLAIN", 170)] {
        let finto: FiloFinto = Arc::new(move |_: &str, _: u16| Ok(Box::new(Eco(b"* OK\r\n".to_vec(), capacita.into(), prima)) as Box<dyn Filo>));
        p.innesta("posta.filo", finto);
        let e = collega("anna@esempio.it", "imap.esempio.it", segreta, &Ferma::nuovo()).unwrap_err().to_string();
        assert!(e.contains("ha rifiutato l'accesso") && !e.contains("Zq7") && !e.contains("AGFu") && !e.contains("vB3") && !e.contains("wq7"), "{e}");
    }
    let c = casella(&p, vec![cassetta("INBOX", vec![])]);
    // senza AUTH=PLAIN si usa LOGIN, con le virgolette protette
    c.lock().unwrap().password = r#"a"b\c"#;
    c.lock().unwrap().capacita = "";
    collega("anna@esempio.it", "imap.esempio.it", r#"a"b\c"#, &Ferma::nuovo()).unwrap();
    for cattiva in ["a\r\nO9 DELETE INBOX", ""] {
        assert!(collega("anna@esempio.it", "imap.esempio.it", cattiva, &Ferma::nuovo()).is_err());
    }
}

#[test]
fn senza_posto_non_si_comincia() {
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("uno", "1"))])]);
    let (a, _) = collegata(&p);
    p.innesta("archivi.spazio_libero", 1000u64);
    let e = copia(&a.id, &Ferma::nuovo(), &|_| {}).unwrap_err().to_string();
    assert!(e.contains("Non c'è posto"), "{e}");
    assert_eq!(c.lock().unwrap().dati, 0);
}

/// Il login nel browser: Microsoft torna su «localhost», non vuole segreti e cambia il token di
/// rinnovo ogni volta; se la rete cade si rientra con un token nuovo.
#[test]
fn outlook_dal_browser() {
    use super::super::prove::{browser_finto, finti, su};
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("Uno", "1")), (2, 0, semplice("Due", "2"))])]);
    {
        let mut c = c.lock().unwrap();
        (c.host, c.capacita, c.gettoni) = ("outlook.office365.com", "AUTH=PLAIN AUTH=XOAUTH2", vec!["acc-0"]);
    }
    let giro = std::sync::atomic::AtomicUsize::new(0);
    let chiamate = finti(
        &p,
        vec![su("https://login.microsoftonline.com/common/oauth2/v2.0/token", move |r| {
            let corpo = String::from_utf8_lossy(r.corpo.as_deref().unwrap()).to_string();
            let n = giro.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert!(!corpo.contains("client_secret"), "{corpo}");
            if n == 0 {
                assert!(corpo.contains("code=cod1") && corpo.contains("code_verifier=") && corpo.contains("redirect_uri=http%3A%2F%2Flocalhost%3A"), "{corpo}");
            } else {
                assert!(corpo.contains(&format!("refresh_token=rin-{}", n - 1)), "sempre l'ultimo: {corpo}");
            }
            (200, serde_json::json!({"access_token": format!("acc-{n}"), "refresh_token": format!("rin-{n}")}))
        })],
    );
    let f = &accesso::OUTLOOK;
    let apri = |url: &str| {
        assert!(url.starts_with("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?") && url.contains("login_hint=anna%40esempio.it"), "{url}");
        assert!(url.contains("IMAP.AccessAsUser.All") && url.contains("offline_access") && url.contains("code_challenge_method=S256"), "{url}");
        browser_finto(url)
    };
    let e = collega_dal_browser(f, "anna@esempio.it", &Ferma::nuovo(), &apri).unwrap_err().to_string();
    assert!(e.contains("Client ID") && e.contains("Outlook"), "{e}");
    super::super::oauth::metti_client_id("Outlook", "11111111-2222-3333-4444-555555555555").unwrap();
    assert!(collega_dal_browser(f, "senza chiocciola", &Ferma::nuovo(), &apri).is_err());
    assert!(chiamate.lock().unwrap().is_empty(), "niente rete prima del tempo");
    let a = collega_dal_browser(f, " anna@esempio.it ", &Ferma::nuovo(), &apri).unwrap();
    assert_eq!((a.id.as_str(), a.indirizzo.as_str()), ("posta|outlook.office365.com|anna@esempio.it", "outlook.office365.com"));
    assert_eq!(chiamate.lock().unwrap().len(), 1, "il token del login vale per il primo collegamento");

    // la rete cade a meta': ogni rientro chiede un token nuovo, con l'ultimo rinnovo avuto
    {
        let mut c = c.lock().unwrap();
        (c.gettoni, c.cade_dopo) = (vec!["acc-1", "acc-2"], 1);
    }
    let copie = p.t.join("copie").display().to_string();
    super::super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    assert_eq!(copia_di(&a).nuovi, 2);
    assert_eq!(chiamate.lock().unwrap().len(), 3);
    assert!(token(&a.id).unwrap().contains(r#""rinnovo":"rin-2""#));
    // niente token fra le impostazioni
    let scritto = fs::read_to_string(super::super::cartella().join("servizi.json")).unwrap();
    assert!(!scritto.contains("rin-") && !scritto.contains("acc-"));
}

/// Gmail: il secret si manda se c'e'; un rifiuto dice cosa controllare, mai il token.
#[test]
fn gmail_dal_browser_e_rifiuti() {
    use super::super::prove::{browser_finto, finti, su};
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![(1, 11, semplice("Uno", "1"))])]);
    {
        let mut c = c.lock().unwrap();
        (c.host, c.capacita, c.gettoni) = ("imap.gmail.com", "AUTH=XOAUTH2 X-GM-EXT-1", vec!["acc-buono"]);
    }
    let risposte = Arc::new(Mutex::new(vec![
        (400, serde_json::json!({"error": "invalid_grant", "error_description": "AADSTS70008: scaduto <b> anna@esempio.it"})),
        (200, serde_json::json!({"access_token": "acc-buono"})),
        (200, serde_json::json!({"access_token": "acc-buono", "refresh_token": "rin"})),
        (200, serde_json::json!({"access_token": "acc-buono"})),
        (200, serde_json::json!({"access_token": "acc-male", "refresh_token": "rin"})),
    ]));
    let chiamate = finti(&p, vec![su("https://oauth2.googleapis.com/token", move |_| risposte.lock().unwrap().pop().unwrap())]);
    super::super::oauth::metti_client_id("Gmail", "1-a.apps.googleusercontent.com").unwrap();
    let f = accesso::fornitore("gmail").unwrap();
    let entra = || collega_dal_browser(f, "anna@esempio.it", &Ferma::nuovo(), &browser_finto);
    let e = entra().unwrap_err().to_string();
    assert!(e.contains("Invalid credentials") && e.contains("stesso indirizzo") && !e.contains("acc-male"), "{e}");
    let e = entra().unwrap_err().to_string();
    assert!(e.contains("token"), "senza rinnovo la copia dopo non andrebbe: {e}");
    assert!(super::super::carica().unwrap().account.is_empty());
    super::super::oauth::metti_segreto("Gmail", "sec-g").unwrap();
    let a = entra().unwrap();
    let ultima = chiamate.lock().unwrap().last().unwrap().clone();
    assert!(ultima.contains("client_secret=sec-g"), "{ultima}");
    let copie = p.t.join("copie").display().to_string();
    super::super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    assert_eq!(copia_di(&a).nuovi, 1);
    assert!(token(&a.id).unwrap().contains(r#""rinnovo":"rin""#), "Google non lo cambia: resta quello");
    let e = copia(&a.id, &Ferma::nuovo(), &|_| {}).unwrap_err().to_string();
    assert!(e.contains("collega di nuovo") && e.ends_with("(invalid_grant, AADSTS70008)"), "{e}");
    // un server che non lo sa fare, e dati salvati da una versione che conosce altri servizi
    c.lock().unwrap().capacita = "AUTH=PLAIN";
    assert!(accesso::Accesso::salvato("k", "\u{1}oauth:Altro:x").is_err());
    assert!(matches!(accesso::Accesso::salvato("k", "oauth:Gmail:x"), Ok(accesso::Accesso::Password(_))));
}

/// Due caselle Gmail con due app, server dei token occupato, account scollegato o con l'indirizzo
/// cambiato a mano: il token va solo dove deve e non resta dove non deve.
#[test]
fn accessi_dal_browser_ai_confini() {
    use super::super::oauth::{client_id, metti_client_id, metti_segreto, segreto};
    use super::super::prove::{browser_finto, finti, su};
    let p = Prova::nuova();
    let c = casella(&p, vec![cassetta("INBOX", vec![(1, 0, semplice("Uno", "1"))])]);
    {
        let mut c = c.lock().unwrap();
        (c.host, c.capacita, c.gettoni) = ("imap.gmail.com", "AUTH=XOAUTH2", vec!["acc"]);
    }
    let codici: Arc<Mutex<Vec<(u16, serde_json::Value)>>> = Arc::default();
    let dopo = codici.clone();
    let chiamate = finti(
        &p,
        vec![su("https://oauth2.googleapis.com/token", move |r| {
            let corpo = String::from_utf8_lossy(r.corpo.as_deref().unwrap()).to_string();
            let chi = if corpo.contains("client_id=app-anna") { "rin-anna" } else { "rin-mario" };
            dopo.lock().unwrap().pop().unwrap_or((200, serde_json::json!({"access_token": "acc", "refresh_token": chi})))
        })],
    );
    let copie = p.t.join("copie").display().to_string();
    super::super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    let ferma = Ferma::nuovo();
    // ogni account tiene la sua app, anche quando in «Imposta app…» ce n'e' un'altra
    metti_segreto("Gmail", "sec-anna").unwrap();
    metti_client_id("Gmail", "app-anna").unwrap();
    assert!(segreto("Gmail").is_some(), "la prima volta il secret puo' arrivare prima del Client ID");
    let anna = collega_dal_browser(&accesso::GMAIL, "anna@esempio.it", &ferma, &browser_finto).unwrap();
    assert!(!metti_client_id("Gmail", "app-anna").unwrap());
    assert!(segreto("Gmail").is_some(), "stessa app: resta");
    assert!(metti_client_id("Gmail", "app-mario").unwrap(), "chi chiama deve richiederlo");
    assert!(segreto("Gmail").is_none() && client_id("Gmail").unwrap() == "app-mario", "app nuova: via il secret vecchio");
    let mario = collega_dal_browser(&accesso::GMAIL, "mario@esempio.it", &ferma, &browser_finto).unwrap();
    assert_eq!((copia_di(&anna).nuovi, copia_di(&mario).nuovi), (1, 1));
    {
        let c = chiamate.lock().unwrap();
        let (a, m) = (&c[c.len() - 2], &c[c.len() - 1]);
        assert!(a.contains("client_id=app-anna") && a.contains("client_secret=sec-anna") && a.contains("refresh_token=rin-anna"), "{a}");
        assert!(m.contains("client_id=app-mario") && !m.contains("client_secret") && m.contains("refresh_token=rin-mario"), "{m}");
    }

    // il server dei token e' occupato: si riprova come per una caduta; se non passa si dice chi e'
    let occupato = |n: usize| *codici.lock().unwrap() = vec![(503, serde_json::json!({})); n];
    occupato(9);
    assert_eq!(copia_di(&anna).gia, 1);
    occupato(1000);
    let e = copia(&anna.id, &ferma, &|_| {}).unwrap_err().to_string();
    assert!(e.contains("Gmail") && e.contains("503"), "{e}");
    // un 503 e poi la casella che non risponde: il motivo e' l'ultimo, non il primo
    occupato(4);
    let mut accesso = accesso::Accesso::salvato(&anna.id, &token(&anna.id).unwrap()).unwrap();
    let mut giro = || entra("imap.gmail.com", PORTA, "anna@esempio.it", &mut accesso, &ferma).is_err();
    assert!(giro());
    c.lock().unwrap().occupato = 1000;
    assert!(giro());
    assert!(accesso.guasto().is_none());
    c.lock().unwrap().occupato = 0;
    // l'app sbagliata non si aggiusta ricollegando: si dice dove guardare
    *codici.lock().unwrap() = vec![(401, serde_json::json!({"error": "invalid_client"}))];
    let e = copia(&anna.id, &ferma, &|_| {}).unwrap_err().to_string();
    assert!(e.contains("Imposta app") && e.contains("(invalid_client)"), "{e}");

    // l'indirizzo cambiato a mano nel file: nessun token chiesto, nessun collegamento
    let prima = chiamate.lock().unwrap().len();
    for altro in ["imap.altro.example", "imap.gmail.com:1993"] {
        super::super::modifica(|i| {
            i.account.iter_mut().find(|a| a.id == anna.id).unwrap().indirizzo = altro.into();
            Ok(())
        })
        .unwrap();
        let e = copia(&anna.id, &ferma, &|_| {}).unwrap_err().to_string();
        assert!(e.contains("collega di nuovo"), "{e}");
    }
    assert_eq!(chiamate.lock().unwrap().len(), prima);

    // scollegare: non durante una copia; dopo, un rinnovo in ritardo non rimette l'accesso sul disco
    let chiave = super::super::chiave(&mario.id);
    let suo = token(&mario.id).unwrap();
    let copia_in_corso = blocco(&mario.id).unwrap();
    assert!(super::super::scollega(&mario.id).unwrap_err().to_string().contains("già in corso"));
    assert!(crate::spotify::chiavi::presente(&chiave), "rifiutato: tutto com'era");
    drop(copia_in_corso);
    super::super::cambia_token(&mario.id, "un altro", "vecchio").unwrap();
    assert_eq!(*token(&mario.id).unwrap(), *suo, "ricollegato nel frattempo: tiene il suo");
    super::super::cambia_token(&mario.id, &suo, "nuovo").unwrap();
    assert_eq!(token(&mario.id).unwrap().as_str(), "nuovo");
    assert!(super::super::scollega(&crate::spotify::impronta(&mario.id)).unwrap());
    assert!(super::super::cambia_token(&mario.id, "nuovo", "tardi").is_err());
    assert!(!crate::spotify::chiavi::presente(&chiave));
}

#[test]
fn server_e_indirizzi() {
    let _p = Prova::nuova();
    assert_eq!(server_per("anna@gmail.com").unwrap(), "imap.gmail.com");
    assert_eq!(server_per("anna@Libero.it").unwrap(), "imapmail.libero.it");
    assert_eq!(server_per("anna@miazienda.example").unwrap(), "imap.miazienda.example");
    assert_eq!(server_per("anna").unwrap(), "");
    for m in ["a@outlook.it", "a@hotmail.com", "a@live.com", "a@proton.me"] {
        assert!(server_per(m).is_err(), "{m}");
    }
    assert_eq!(server_valido(" IMAPS://imap.esempio.it:1993/ ").unwrap(), ("imap.esempio.it".into(), 1993));
    for s in ["", "a b.it", "imap.esempio.it:143", "imap.esempio.it:0", "http://x.it", "x.it/../y"] {
        assert!(server_valido(s).is_err(), "{s}");
    }
    assert!(server_valido("imap.live-azienda.it").is_ok());
    // Microsoft: con la password si dice subito dove andare, senza mandarla a nessuno
    let e = collega("a@azienda.example", "outlook.office365.com", "x", &Ferma::nuovo()).unwrap_err().to_string();
    assert!(e.contains("Collega Outlook"), "{e}");
    assert_eq!(nome_leggibile(b"Posta &- altro &ZeVnLIqe-"), "Posta & altro 日本語");
    assert_eq!(nome_leggibile(b"&rotto"), "&rotto");
    assert!(dentro("INBOX/a").is_some() && dentro("../a").is_none() && dentro("/a").is_none());
    // fuori da Windows «C:» e' un nome di cartella come un altro, e resta dentro la copia
    assert_eq!(dentro("C:/a").is_none(), cfg!(windows));
}

/// Un server ostile: misure assurde, parentesi senza fine, risposte a caso. Errore pulito, mai un crollo.
#[test]
fn risposte_ostili() {
    let p = Prova::nuova();
    struct Fisso(io::Cursor<Vec<u8>>);
    impl Read for Fisso {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Fisso {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let ferma = Ferma::nuovo();
    // tanti blocchi grandi nella stessa risposta: il tetto vale per tutti insieme
    let mut blocchi = b"* 1 FETCH (X {10000000}\r\n".to_vec();
    blocchi.extend(std::iter::repeat_n(b'x', 10_000_000));
    blocchi.extend(b" Y {10000000}\r\n");
    blocchi.extend(std::iter::repeat_n(b'x', 10_000_000));
    blocchi.extend(b")\r\nO1 OK\r\n");
    let finto: FiloFinto = Arc::new(move |_: &str, _: u16| Ok(Box::new(Fisso(io::Cursor::new([b"* OK\r\n", &blocchi[..]].concat()))) as Box<dyn Filo>));
    p.innesta("posta.filo", finto);
    assert!(matches!(Imap::apri("imap.esempio.it", 993, &ferma).unwrap().elenco(1), Err(Guasto::Altro(_))));
    let parentesi = format!("* 1 FETCH {}\r\nO1 OK\r\n", "(".repeat(100_000));
    for coda in ["* 1 FETCH (UID 1 BODY[] {99999999999999999999}\r\n", "* 1 FETCH (UID 1 BODY[] {4294967295}\r\nabc", parentesi.as_str(), "Z9 OK\r\n", "* )))((\" \\\r\nO1 OK\r\n", ""] {
        let tutto = format!("* OK ciao\r\n{coda}").into_bytes();
        let finto: FiloFinto = Arc::new(move |_: &str, _: u16| Ok(Box::new(Fisso(io::Cursor::new(tutto.clone()))) as Box<dyn Filo>));
        p.innesta("posta.filo", finto);
        let mut i = Imap::apri("imap.esempio.it", 993, &ferma).unwrap();
        let _ = i.elenco(1);
    }
    let finto: FiloFinto = Arc::new(|_: &str, _: u16| Ok(Box::new(Fisso(io::Cursor::new(b"HTTP/1.1 400\r\n".to_vec()))) as Box<dyn Filo>));
    p.innesta("posta.filo", finto);
    assert!(Imap::apri("imap.esempio.it", 993, &ferma).is_err());
}

/// Messaggi storti: si leggono senza crollare e il file completo resta.
#[test]
fn messaggi_storti() {
    let _p = Prova::nuova();
    for m in [&b""[..], b"\0\0\0", b"Subject", b"Content-Type: multipart/mixed; boundary=\r\n\r\n--\r\n", "Subject: \u{202e}gnp.exe\r\n\r\ncid:".as_bytes()] {
        let l = messaggio::leggi(m, 5);
        assert!(!l.oggetto.contains('\u{202e}'));
        messaggio::in_html(&l, "allegati");
        messaggio::in_testo(&l);
    }
    assert_eq!(nome_corto("CON", 40), "CON_");
    assert_eq!(nome_corto(&format!("{}.pdf", "a".repeat(300)), 20), format!("{}.pdf", "a".repeat(16)));
    assert_eq!(nome_corto("..", 40), t("Senza titolo"));
}

/// Un Dovecot vero in un contenitore (127.0.0.1, senza TLS: qui si prova il protocollo).
/// `ORGANIZER_DOVECOT="porta|utente|password|cartella d'uscita"`.
#[test]
#[ignore = "serve il contenitore con Dovecot"]
fn dovecot_vero() {
    let p = Prova::nuova();
    let v = crate::ambiente::variabile_piena("ORGANIZER_DOVECOT").unwrap();
    let v: Vec<&str> = v.split('|').collect();
    let porta: u16 = v[0].parse().unwrap();
    let finto: FiloFinto = Arc::new(move |_: &str, _: u16| {
        let s = std::net::TcpStream::connect(("127.0.0.1", porta))?;
        s.set_read_timeout(Some(Duration::from_millis(500)))?;
        Ok(Box::new(s) as Box<dyn Filo>)
    });
    p.innesta("posta.filo", finto);
    super::super::modifica(|i| {
        i.destinazione = v[3].to_string();
        Ok(())
    })
    .unwrap();
    let a = collega(v[1], "imap.esempio.it", v[2], &Ferma::nuovo()).unwrap();
    for _ in 0..2 {
        let inizio = Instant::now();
        println!("{} ({:?})", riassunto("prova", &copia_di(&a)), inizio.elapsed());
    }
}

/// La cifratura vera: un server buono risponde, un certificato scaduto o di un altro nome no.
/// Nessun accesso, nessuna password.
#[test]
#[ignore = "serve internet"]
fn tls_vero() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_SENZA_RETE", None);
    let ferma = Ferma::nuovo();
    assert!(Imap::apri("imap.gmail.com", 993, &ferma).is_ok());
    for h in ["expired.badssl.com", "wrong.host.badssl.com", "self-signed.badssl.com"] {
        match Imap::apri(h, 443, &ferma) {
            Err(Guasto::Altro(e)) => assert!(e.to_string().contains("connessione cifrata"), "{h}: {e}"),
            Err(Guasto::Rete) => panic!("{h}: errore di rete, non di certificato"),
            Ok(_) => panic!("{h}: accettato"),
        }
    }
}

/// Una casella vera, solo a mano: `ORGANIZER_POSTA="utente|server|password" cargo test posta_vera -- --ignored`.
/// Google e Microsoft veri, con un token finto: il rifiuto si legge fino in fondo.
#[test]
#[ignore = "serve internet"]
fn oauth_vero() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_SENZA_RETE", None);
    let ferma = Ferma::nuovo();
    for f in [&accesso::GMAIL, &accesso::OUTLOOK] {
        let mut i = Imap::apri(accesso::server(f), PORTA, &ferma).unwrap_or_else(|_| panic!("{} non risponde", f.app));
        let no = i.entra_con_token("prova@example.com", "ya29.finto").unwrap_or_else(|_| panic!("{}: rete", f.app)).unwrap_err();
        println!("{}: {no}", f.app);
        assert!(!no.contains("browser") && !no.contains("finto"), "{no}");
    }
}

#[test]
#[ignore = "serve una casella vera"]
fn posta_vera() {
    let p = Prova::nuova();
    let v = crate::ambiente::variabile_piena("ORGANIZER_POSTA").unwrap();
    let mut v = v.split('|');
    let (utente, server, password) = (v.next().unwrap(), v.next().unwrap(), v.next().unwrap());
    let copie = p.t.join("copie").display().to_string();
    super::super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    let a = collega(utente, server, password, &Ferma::nuovo()).unwrap();
    println!("{}", riassunto("x", &copia_di(&a)));
}
