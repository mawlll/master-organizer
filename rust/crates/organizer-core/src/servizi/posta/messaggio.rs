// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un messaggio di posta reso leggibile: chi, a chi, quando, il testo e gli allegati.
//!
//! Il contenuto lo scrive uno sconosciuto. La pagina che ne esce non esegue niente e non chiama
//! nessuno: il messaggio sta in un riquadro chiuso (`sandbox`, senza script) e le regole della
//! pagina (CSP) lasciano passare solo le immagini che erano dentro il messaggio. Un'immagine
//! esterna direbbe a chi scrive quando e da dove la si apre.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use encoding_rs::{Encoding, ISO_2022_JP, UTF_8, WINDOWS_1252};
use mail_parser::decoders::html::html_to_text;
use mail_parser::{AddressList, DecodeProblems, MessageParser, MessagePart, MessageRef, PartKind};
use unicode_normalization::UnicodeNormalization;

use super::imap::{base64, invisibile};
use super::peso;
use crate::lingua::{t, tf};

/// Le immagini dentro il testo restano nella pagina fino a questa misura in tutto.
const IMMAGINI_NELLA_PAGINA: usize = 30 * 1024 * 1024;
/// Quanto possono pesare in tutto i richiami alle immagini: oltre, il richiamo resta vuoto.
const RICHIAMI_NELLA_PAGINA: usize = 60 * 1024 * 1024;
/// Oltre questa misura l'HTML non si mostra: resta il testo.
const HTML_MASSIMO: usize = 16 * 1024 * 1024;
const NOME_ALLEGATO: usize = 90;
/// I nomi si contano anche in byte: Linux si ferma a 255, e un ideogramma ne vale 3.
const BYTE_NOME: usize = 180;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Letto {
    pub da: String,
    pub a: String,
    pub cc: String,
    pub oggetto: String,
    /// quando e' stato scritto (unix); 0 = non si sa
    pub data: i64,
    /// (nome sicuro e unico, contenuto)
    pub allegati: Vec<(String, Vec<u8>)>,
    /// il testo semplice
    pub testo: String,
    /// il corpo in HTML, reso innocuo (immagini interne al loro posto); vuoto = solo testo
    pub html: String,
    /// i messaggi dentro questo (posta certificata, inoltri), coi loro allegati gia' fra i nostri
    pub interni: Vec<Letto>,
}

/// Una riga sola, senza caratteri che ingannano chi legge.
pub fn riga(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|&c| !invisibile(c)).take(1000).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn indirizzi(l: Option<AddressList<'_>>) -> String {
    let Some(l) = l else { return String::new() };
    let uno = |nome: Option<&str>, posta: Option<&str>| match (nome.map(riga).filter(|n| !n.is_empty()), posta.map(riga)) {
        (Some(n), Some(p)) if n != p => format!("{n} <{p}>"),
        (_, Some(p)) => p,
        (Some(n), None) => n,
        _ => String::new(),
    };
    let tutti: Vec<String> = l.mailboxes().take(500).map(|m| uno(m.name(), m.address())).filter(|s| !s.is_empty()).collect();
    tutti.join(", ")
}

/// Un nome di file o di cartella sicuro, al piu' `tetto` caratteri; l'estensione resta.
pub fn nome_corto(nome: &str, tetto: usize) -> String {
    let nome: String = nome.chars().filter(|&c| !invisibile(c)).collect();
    let (base, est) = match nome.rsplit_once('.') {
        Some((b, e)) if !b.trim().is_empty() && !e.is_empty() && e.chars().count() <= 10 && e.chars().all(char::is_alphanumeric) => (b, format!(".{e}")),
        _ => (nome.as_str(), String::new()),
    };
    if nome.chars().count() <= tetto && nome.len() <= BYTE_NOME {
        return crate::media::nome_sicuro(&nome);
    }
    let base = tagliato(base, tetto.saturating_sub(est.chars().count()), BYTE_NOME.saturating_sub(est.len()));
    crate::media::nome_sicuro(&format!("{}{est}", base.trim_end_matches([' ', '.'])))
}

/// I primi `caratteri`, e comunque al piu' `byte` byte.
pub fn tagliato(s: &str, caratteri: usize, byte: usize) -> &str {
    let fine = s.char_indices().nth(caratteri).map_or(s.len(), |(i, _)| i);
    &s[..s.floor_char_boundary(fine.min(byte))]
}

/// Il nome come lo confronta il disco: senza maiuscole e, per il Mac, con gli accenti in una forma
/// sola («e'» in un carattere o in due e' lo stesso file).
pub fn uguale(nome: &str) -> String {
    nome.nfc().collect::<String>().to_lowercase()
}

/// `nome`, o `nome (2)` se c'e' gia' (senza guardare le maiuscole ne' come sono scritti gli accenti).
fn unico(nome: String, usati: &mut HashSet<String>) -> String {
    let mut n = nome.clone();
    let mut i = 2;
    while !usati.insert(uguale(&n)) {
        n = match nome.rsplit_once('.') {
            Some((b, e)) if !b.is_empty() => format!("{b} ({i}).{e}"),
            _ => format!("{nome} ({i})"),
        };
        i += 1;
    }
    n
}

/// `image/png`, solo coi caratteri ammessi; vuoto se manca.
fn tipo(p: &MessagePart<'_>) -> String {
    let Some(c) = p.content_type() else { return String::new() };
    let s = format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")).to_lowercase();
    if s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/+-.".contains(&b)) { s } else { String::new() }
}

fn estensione(tipo: &str) -> &'static str {
    match tipo {
        "image/jpeg" | "image/jpg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/svg+xml" => ".svg",
        "application/pdf" => ".pdf",
        "application/zip" => ".zip",
        "text/calendar" => ".ics",
        "text/plain" => ".txt",
        "text/html" => ".html",
        "text/csv" => ".csv",
        "message/rfc822" => ".eml",
        _ => ".bin",
    }
}

/// Quanto si e' raccolto finora leggendo un messaggio e quelli che contiene.
#[derive(Default)]
struct Raccolta {
    allegati: Vec<(String, Vec<u8>)>,
    usati: HashSet<String>,
    /// immagini diverse messe nella pagina
    peso: usize,
    /// byte aggiunti alla pagina dai richiami: la stessa immagine puo' essere chiamata mille volte
    incollati: usize,
    interni: Vec<Letto>,
    /// byte presi dai messaggi interni (che stanno gia' nel loro `.eml`) e il loro tetto
    doppi: usize,
    doppi_massimi: usize,
}

impl Raccolta {
    fn allega(&mut self, nome: &str, dati: Vec<u8>) {
        let nome = unico(nome_corto(nome, NOME_ALLEGATO), &mut self.usati);
        self.allegati.push((nome, dati));
    }
}

/// Legge un messaggio intero; `arrivo` vale come data se il messaggio non ne ha una sensata.
/// Un messaggio che non si capisce torna quasi vuoto: il file completo si salva lo stesso.
pub fn leggi(grezzo: &[u8], arrivo: i64) -> Letto {
    let grezzo = intestazione_leggibile(grezzo);
    let Some(m) = MessageParser::new().parse(&grezzo[..]) else { return Letto { data: arrivo, ..Default::default() } };
    let mut r = Raccolta { doppi_massimi: grezzo.len().max(64 * 1024 * 1024), ..Default::default() };
    let mut l = uno(m.root(), arrivo, 0, &mut r);
    l.allegati = r.allegati;
    l.interni = r.interni;
    l
}

/// Le intestazioni vecchie a 8 bit senza codifica («Societ\xE0») in UTF-8; il corpo non si tocca.
fn intestazione_leggibile(grezzo: &[u8]) -> Cow<'_, [u8]> {
    let fine = grezzo.windows(2).position(|w| w == b"\n\n").map(|p| p + 1).into_iter().chain(grezzo.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 2)).min().unwrap_or(grezzo.len());
    let (testa, corpo) = grezzo.split_at(fine);
    if std::str::from_utf8(testa).is_ok() {
        return Cow::Borrowed(grezzo);
    }
    let mut tutto = Vec::with_capacity(grezzo.len() + 64);
    for riga in testa.split_inclusive(|&b| b == b'\n') {
        match std::str::from_utf8(riga) {
            Ok(_) => tutto.extend_from_slice(riga),
            Err(_) => tutto.extend_from_slice(WINDOWS_1252.decode_without_bom_handling(riga).0.as_bytes()),
        }
    }
    tutto.extend_from_slice(corpo);
    Cow::Owned(tutto)
}

/// Un messaggio; quelli che contiene (posta certificata, inoltri) finiscono in `r.interni`.
fn uno(m: MessageRef<'_>, arrivo: i64, livello: usize, r: &mut Raccolta) -> Letto {
    let mut l = Letto { data: arrivo, ..Default::default() };
    let h = m.headers();
    l.da = indirizzi(h.from().or_else(|| h.sender()));
    l.a = indirizzi(h.to());
    l.cc = indirizzi(h.cc());
    l.oggetto = h.subject().map(riga).unwrap_or_default();
    if let Some(d) = h.date().filter(|d| d.is_valid()).map(|d| d.to_timestamp()) {
        // date impossibili (1970, 2098) le scrive chi manda spazzatura
        if d > 315_532_800 && d < chrono::Utc::now().timestamp() + 2 * 86_400 {
            l.data = d;
        }
    }

    let mut immagini: HashMap<String, String> = HashMap::new();
    for p in m.parts() {
        if p.is_multipart() || (p.is_text() && !p.is_attachment() && (p.in_text_body() || p.in_html_body())) {
            continue;
        }
        let tipo = if p.is_message() { "message/rfc822".to_string() } else { tipo(&p) };
        let dati = p.decoded().into_owned();
        if livello > 0 {
            r.doppi = r.doppi.saturating_add(dati.len());
            if r.doppi > r.doppi_massimi {
                continue; // resta comunque nel suo .eml
            }
        }
        let nome = nome_della_parte(&p).or_else(|| {
            p.nested().map(|n| format!("{}.eml", n.headers().subject().map(riga).filter(|s| !s.is_empty()).unwrap_or_else(|| t("messaggio"))))
        });
        let nome = nome.unwrap_or_else(|| format!("{}{}", t("allegato"), estensione(&tipo)));
        if tipo.starts_with("image/") && r.peso.saturating_add(dati.len()) <= IMMAGINI_NELLA_PAGINA {
            r.peso += dati.len();
            let dentro = format!("data:{tipo};base64,{}", base64(&dati));
            if let Some(id) = p.content_id() {
                immagini.insert(id.trim_matches(['<', '>']).to_string(), dentro.clone());
            }
            immagini.insert(format!("parte:{}", p.id()), dentro);
        }
        let chiusi = if tipo == "application/ms-tnef" || nome.eq_ignore_ascii_case("winmail.dat") { da_winmail(&dati) } else { Vec::new() };
        r.allega(&nome, dati);
        for (nome, dati) in chiusi {
            r.allega(&nome, dati);
        }
        if let Some(n) = p.nested().filter(|_| livello < 4 && r.interni.len() < 50) {
            let posto = r.interni.len();
            r.interni.push(Letto::default()); // prima chi contiene, poi chi e' contenuto
            let interno = uno(n, 0, livello + 1, r);
            r.interni[posto] = interno;
        }
    }

    let testi: Vec<String> = m
        .text_body()
        .filter(MessagePart::is_text)
        .map(|p| if matches!(p.kind(), PartKind::Html) { html_to_text(&testo_di(&p)) } else { testo_di(&p) })
        .collect();
    l.testo = testi.join("\n\n");
    let pagine: Vec<String> = m.html_body().filter(|p| matches!(p.kind(), PartKind::Html)).map(|p| testo_di(&p)).collect();
    // troppo grande o fatto per bloccare chi lo legge: resta il testo
    if !pagine.is_empty() && pagine.iter().map(String::len).sum::<usize>() <= HTML_MASSIMO && pagine.iter().all(|h| peso::leggibile(h)) {
        for p in m.html_body() {
            if matches!(p.kind(), PartKind::Html) {
                l.html.push_str(&con_immagini(&innocuo(&testo_di(&p)), &immagini, &mut r.incollati));
            } else if p.is_text() {
                let _ = write!(l.html, "<pre style=\"white-space:pre-wrap\">{}</pre>", protetto(&testo_di(&p)));
            } else if let Some(d) = immagini.get(&format!("parte:{}", p.id())) {
                let _ = write!(l.html, "<p><img src=\"{d}\" style=\"max-width:100%\"></p>");
            }
        }
    }
    l
}

/// Il nome scritto nella parte, anche a 8 bit senza codifica.
fn nome_della_parte(p: &MessagePart<'_>) -> Option<String> {
    let nome = p.attachment_name()?;
    if nome.contains('\u{FFFD}') && std::str::from_utf8(p.raw_headers()).is_err() {
        let mut testa = WINDOWS_1252.decode_without_bom_handling(p.raw_headers()).0.into_owned();
        testa.push_str("\r\n\r\n");
        if let Some(n) = MessageParser::new().parse(testa.as_bytes()).and_then(|m| m.root_part().attachment_name().map(riga)) {
            return Some(n).filter(|n| !n.is_empty());
        }
    }
    Some(riga(nome)).filter(|n| !n.is_empty())
}

/// Il testo di una parte. Senza una codifica dichiarata (o con una sbagliata) si guarda quella
/// scritta nella pagina, poi quella dei PC occidentali di allora: meglio di una fila di punti di domanda.
fn testo_di(p: &MessagePart<'_>) -> String {
    let Some((testo, problemi)) = p.text_checked() else { return String::new() };
    let detta = p.content_type().and_then(|c| c.attribute("charset")).and_then(|c| Encoding::for_label(c.as_bytes()));
    if detta.is_some_and(|e| e != UTF_8) && !problemi.contains(DecodeProblems::UNKNOWN_CHARSET) {
        return testo.into_owned();
    }
    // lettere accentate giuste = e' davvero UTF-8, qualche byte rotto non cambia la codifica
    if testo.chars().any(|c| !c.is_ascii() && c != '\u{FFFD}') {
        return testo.into_owned();
    }
    let byte = p.decoded();
    let scritta = matches!(p.kind(), PartKind::Html).then(|| codifica_scritta(&byte)).flatten();
    match scritta.or_else(|| std::str::from_utf8(&byte).is_err().then_some(WINDOWS_1252)) {
        Some(e) if e != UTF_8 => e.decode(&byte).0.into_owned(),
        _ => testo.into_owned(),
    }
}

/// `<meta charset=…>` o `<meta … content="text/html; charset=…">` all'inizio della pagina.
fn codifica_scritta(b: &[u8]) -> Option<&'static Encoding> {
    let inizio = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let meta = inizio.split("<meta").skip(1).filter_map(|m| m.split('>').next()).find_map(|m| m.split_once("charset="))?.1;
    let nome: String = meta.trim_start_matches(['"', '\'', ' ']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
    // una pagina che dice «utf-16» ma si legge fin qui non lo e'
    Encoding::for_label(nome.as_bytes()).filter(|e| e.is_ascii_compatible() || *e == ISO_2022_JP)
}

/// Il messaggio HTML senza cio' che chiama la rete da solo (`<link rel=preconnect>`) o porta fuori
/// dal web (collegamenti a file del PC o a cartelle in rete). Gli script non girano comunque.
fn innocuo(html: &str) -> String {
    const PER_TUTTI: &[&str] = &[
        "style", "class", "id", "lang", "dir", "title", "align", "valign", "bgcolor", "background", "width", "height", "border",
        "cellpadding", "cellspacing", "color", "face", "size", "nowrap", "hspace", "vspace",
    ];
    let mut a = ammonia::Builder::default();
    a.add_tags(["style", "font", "center", "big", "tt", "u", "s", "strike"])
        .rm_clean_content_tags(["style"])
        .add_tag_attributes("style", ["type", "media"])
        .add_generic_attributes(PER_TUTTI)
        .url_schemes(["http", "https", "mailto", "tel", "cid", "data"].into())
        .url_relative(ammonia::UrlRelative::Deny)
        .attribute_filter(|tag, nome, valore| {
            let fuori = tag != "img" && nome == "href" && ["data:", "cid:"].iter().any(|s| valore.trim_start().get(..s.len()).is_some_and(|v| v.eq_ignore_ascii_case(s)));
            (!fuori).then_some(valore.into())
        });
    a.clean(html).to_string()
}

/// Gli allegati chiusi in `winmail.dat` (il formato di Outlook che gli altri programmi non aprono).
fn da_winmail(b: &[u8]) -> Vec<(String, Vec<u8>)> {
    let intero = |da: usize| b.get(da..da + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    let mut fuori: Vec<(String, Vec<u8>)> = Vec::new();
    if intero(0) != Some(0x223E_9F78) {
        return fuori;
    }
    let mut i = 6;
    // ogni voce: livello (1), codice (4), lunghezza (4), dati, somma (2)
    while let (Some(codice), Some(n)) = (intero(i + 1), intero(i + 5)) {
        let da = i + 9;
        let Some(dati) = usize::try_from(n).ok().and_then(|n| da.checked_add(n)).and_then(|a| b.get(da..a)) else { break };
        match codice {
            0x0006_9002 if fuori.len() < 1000 => fuori.push((String::new(), Vec::new())), // ne comincia uno
            0x0001_8010 => {
                if let Some(u) = fuori.last_mut() {
                    let nome = dati.split(|&c| c == 0).next().unwrap_or_default();
                    u.0 = riga(&std::str::from_utf8(nome).map_or_else(|_| WINDOWS_1252.decode(nome).0.into_owned(), str::to_string));
                }
            }
            0x0006_800F => {
                if let Some(u) = fuori.last_mut() {
                    u.1 = dati.to_vec();
                }
            }
            _ => {}
        }
        i = da + dati.len() + 2;
    }
    fuori.retain(|(_, d)| !d.is_empty());
    for (nome, _) in &mut fuori {
        if nome.is_empty() {
            *nome = format!("{}.bin", t("allegato"));
        }
    }
    fuori
}

/// Accorcia i nomi degli allegati perche' il percorso intero si apra anche coi programmi vecchi.
pub fn accorcia(allegati: &mut [(String, Vec<u8>)], tetto: usize) {
    let mut usati = HashSet::new();
    for (nome, _) in allegati {
        *nome = unico(nome_corto(nome, tetto), &mut usati);
    }
}

/// Mette le immagini interne (`cid:…`) al posto dei loro richiami, finche' ci stanno.
fn con_immagini(html: &str, interne: &HashMap<String, String>, incollati: &mut usize) -> String {
    let b = html.as_bytes();
    let mut fuori = String::with_capacity(html.len());
    let (mut da, mut i) = (0, 0);
    while i + 4 <= b.len() {
        if !b[i..i + 4].eq_ignore_ascii_case(b"cid:") {
            i += 1;
            continue;
        }
        let fine = b[i + 4..].iter().position(|c| b"\"'()<> \r\n\t".contains(c)).map_or(b.len(), |n| i + 4 + n);
        let id = &html[i + 4..fine];
        let trovata = interne.get(id).or_else(|| interne.get(&senza_percento(id))).or_else(|| interne.get(&id.replace("&amp;", "&")));
        if let Some(d) = trovata.filter(|d| incollati.saturating_add(d.len()) <= RICHIAMI_NELLA_PAGINA) {
            *incollati += d.len();
            fuori.push_str(&html[da..i]);
            fuori.push_str(d);
            da = fine;
        }
        i = fine;
    }
    fuori.push_str(&html[da..]);
    fuori
}

fn senza_percento(s: &str) -> String {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let due = b.get(i + 1..i + 3).and_then(|x| std::str::from_utf8(x).ok()).and_then(|x| u8::from_str_radix(x, 16).ok());
        match (b[i], due) {
            (b'%', Some(x)) => {
                v.push(x);
                i += 3;
            }
            (x, _) => {
                v.push(x);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// Testo dentro una pagina o fra virgolette: niente tag, niente fine attributo.
pub fn protetto(s: &str) -> String {
    let mut f = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => f.push_str("&amp;"),
            '<' => f.push_str("&lt;"),
            '>' => f.push_str("&gt;"),
            '"' => f.push_str("&quot;"),
            '\'' => f.push_str("&#39;"),
            '\0' => {}
            _ => f.push(c),
        }
    }
    f
}

/// Un percorso relativo dentro un collegamento.
pub fn collegamento(parti: &[&str]) -> String {
    let mut f = String::new();
    for (i, p) in parti.iter().enumerate() {
        if i > 0 {
            f.push('/');
        }
        for b in p.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                f.push(char::from(b));
            } else {
                let _ = write!(f, "%{b:02X}");
            }
        }
    }
    f
}

pub fn data_leggibile(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(unix, 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// Le regole di ogni pagina: niente script, niente rete, niente moduli.
const REGOLE: &str = "default-src 'none'; img-src data:; font-src data:; media-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
const STILE: &str = "body{font:15px/1.5 system-ui,sans-serif;margin:0;color:#1b1f27;background:#f5f6f8}\
main{max-width:1000px;margin:0 auto;padding:20px}h1{font-size:20px;margin:0 0 12px;overflow-wrap:anywhere}h2{font-size:17px;margin:28px 0 8px;overflow-wrap:anywhere}\
table{border-collapse:collapse;width:100%}td,th{text-align:left;vertical-align:top;padding:4px 12px 4px 0}\
th{color:#5c6675;font-weight:500;white-space:nowrap}a{color:#1f5fbf}.nota{color:#5c6675;font-size:13px}\
iframe,pre.corpo{display:block;box-sizing:border-box;width:100%;border:1px solid #d9dde4;border-radius:8px;background:#fff;margin-top:14px}\
iframe{height:75vh}pre.corpo{white-space:pre-wrap;overflow-wrap:anywhere;padding:16px;font:inherit}\
.elenco td{border-top:1px solid #e1e4ea;padding:7px 12px 7px 0;overflow-wrap:anywhere}.elenco td.stretto{white-space:nowrap}";

/// Una pagina intera; `titolo` e' testo, `corpo` HTML gia' sicuro.
pub fn pagina(titolo: &str, corpo: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{REGOLE}\">\
<meta name=\"viewport\" content=\"width=device-width\"><meta name=\"referrer\" content=\"no-referrer\"><title>{}</title><style>{STILE}</style></head>\n<body><main>\n{corpo}\n</main></body></html>\n",
        protetto(titolo)
    )
}

/// La pagina leggibile di un messaggio. `cartella_allegati` = il nome della cartella accanto.
pub fn in_html(l: &Letto, cartella_allegati: &str) -> String {
    let oggetto = titolo(l);
    let mut c = format!("<h1>{}</h1>\n<table>{}", protetto(&oggetto), righe_html(l));
    if !l.allegati.is_empty() {
        let voci: Vec<String> = l
            .allegati
            .iter()
            .map(|(n, d)| {
                let misura = crate::analisi::misura(d.len() as f64);
                format!("<a href=\"{}\">{}</a> ({})", collegamento(&[cartella_allegati, n]), protetto(n), protetto(&misura))
            })
            .collect();
        let _ = write!(c, "<tr><th>{}</th><td>{}</td></tr>", protetto(&t("Allegati")), voci.join("<br>"));
    }
    c.push_str("</table>\n");
    c.push_str(&riquadro(l));
    for i in &l.interni {
        let _ = write!(c, "<h2>{}</h2>\n<table>{}</table>\n{}", protetto(&tf("Messaggio contenuto: {0}", &[&titolo(i)])), righe_html(i), riquadro(i));
    }
    if std::iter::once(l).chain(&l.interni).any(|x| !x.html.is_empty()) {
        let _ = write!(c, "\n<p class=\"nota\">{}</p>", protetto(&t("Le immagini su internet non si caricano: direbbero a chi scrive quando apri il messaggio.")));
    }
    pagina(&oggetto, &c)
}

fn titolo(l: &Letto) -> String {
    if l.oggetto.is_empty() { t("(senza oggetto)") } else { l.oggetto.clone() }
}

/// Chi, a chi, quando: nome e valore, solo quelli che ci sono.
fn intestazione(l: &Letto) -> Vec<(String, String)> {
    [(t("Da"), l.da.clone()), (t("A"), l.a.clone()), (t("Cc"), l.cc.clone()), (t("Data"), data_leggibile(l.data))].into_iter().filter(|(_, v)| !v.is_empty()).collect()
}

fn righe_html(l: &Letto) -> String {
    intestazione(l).iter().map(|(n, v)| format!("<tr><th>{}</th><td>{}</td></tr>", protetto(n), protetto(v))).collect()
}

/// Il corpo di un messaggio: ognuno nel suo riquadro, cosi' uno non nasconde ne' imita l'altro.
fn riquadro(l: &Letto) -> String {
    if l.html.is_empty() {
        return format!("<pre class=\"corpo\">{}</pre>\n", protetto(&l.testo));
    }
    let dentro = format!(
        "<meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{REGOLE}\"><meta http-equiv=\"x-dns-prefetch-control\" content=\"off\"><base target=\"_blank\">{}",
        l.html
    );
    format!("<iframe sandbox=\"allow-popups allow-popups-to-escape-sandbox\" referrerpolicy=\"no-referrer\" srcdoc=\"{}\"></iframe>\n", protetto(&dentro))
}

/// Il messaggio in testo semplice, con l'intestazione.
pub fn in_testo(l: &Letto) -> String {
    let mut s = String::new();
    for (nome, valore) in intestazione(l) {
        let _ = writeln!(s, "{nome}: {valore}");
    }
    if !l.oggetto.is_empty() {
        let _ = writeln!(s, "{}: {}", t("Oggetto"), l.oggetto);
    }
    if !l.allegati.is_empty() {
        let nomi: Vec<&str> = l.allegati.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(s, "{}: {}", t("Allegati"), nomi.join(", "));
    }
    s.push('\n');
    s.push_str(&l.testo.replace("\r\n", "\n"));
    s.push('\n');
    for i in &l.interni {
        let _ = writeln!(s, "\n--- {} ---", tf("Messaggio contenuto: {0}", &[&titolo(i)]));
        for (nome, valore) in intestazione(i) {
            let _ = writeln!(s, "{nome}: {valore}");
        }
        s.push('\n');
        s.push_str(&i.testo.replace("\r\n", "\n"));
        s.push('\n');
    }
    s
}
