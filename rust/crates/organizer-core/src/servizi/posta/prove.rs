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
    /// uid che il server non sa dare: rifiuta tutto il gruppo
    rovinato: u32,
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
                self.attesa = Some(segno.to_string());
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
                    let g = if resto.contains("X-GM-MSGID") { format!(" X-GM-MSGID {gm}") } else { String::new() };
                    self.di(&format!("* {} FETCH (UID {uid} RFC822.SIZE {} INTERNALDATE \" 5-Jan-2024 10:20:30 +0100\"{g})", i + 1, m.len()));
                }
            }
            "UID" => {
                assert!(resto.starts_with("UID FETCH ") && resto.ends_with(" (UID BODY.PEEK[])"), "{resto}");
                let chiesti: Vec<u32> = resto.split(' ').nth(2).unwrap().split(',').map(|n| n.parse().unwrap()).collect();
                let rovinato = chiesti.contains(&c.rovinato);
                for (i, (uid, _, m)) in c.cassette[self.aperta.unwrap()].posta.clone().iter().enumerate() {
                    if !chiesti.contains(uid) || *uid == c.rovinato {
                        continue;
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
        rovinato: 0,
        cade_dopo: 0,
        dati: 0,
        comandi: Vec::new(),
    }));
    let c2 = c.clone();
    let finto: FiloFinto = Arc::new(move |host: &str, porta: u16| {
        assert_eq!((host, porta), ("imap.esempio.it", 993));
        let mut s = Server { c: c2.clone(), fuori: Vec::new(), dentro: Vec::new(), aperta: None, attesa: None, caduto: false };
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
    assert!(!h.contains("<script") && h.contains("&lt;script&gt;"));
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
    for s in ["", "a b.it", "imap.esempio.it:143", "imap.esempio.it:0", "outlook.office365.com", "imap-mail.outlook.com", "http://x.it", "x.it/../y"] {
        assert!(server_valido(s).is_err(), "{s}");
    }
    assert!(server_valido("imap.live-azienda.it").is_ok());
    assert_eq!(nome_leggibile(b"Posta &- altro &ZeVnLIqe-"), "Posta & altro 日本語");
    assert_eq!(nome_leggibile(b"&rotto"), "&rotto");
    assert!(dentro("INBOX/a").is_some() && dentro("../a").is_none() && dentro("C:/a").is_none() && dentro("/a").is_none());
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
