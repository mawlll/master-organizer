// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un messaggio di posta reso leggibile: chi, a chi, quando, il testo e gli allegati.
//!
//! Il contenuto lo scrive uno sconosciuto. La pagina che ne esce non esegue niente e non chiama
//! nessuno: il messaggio sta in un riquadro chiuso (`sandbox`, senza script) e le regole della
//! pagina (CSP) lasciano passare solo le immagini che erano dentro il messaggio. Un'immagine
//! esterna direbbe a chi scrive quando e da dove la si apre.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use mail_parser::{AddressList, MessageParser, MessagePart, PartKind};

use super::imap::{base64, invisibile};
use crate::lingua::t;

/// Le immagini dentro il testo restano nella pagina fino a questa misura in tutto.
const IMMAGINI_NELLA_PAGINA: usize = 30 * 1024 * 1024;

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
    /// il corpo in HTML, com'e' nel messaggio (immagini interne al loro posto); vuoto = solo testo
    pub html: String,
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
    if nome.chars().count() <= tetto {
        return crate::media::nome_sicuro(&nome);
    }
    let base: String = base.chars().take(tetto.saturating_sub(est.chars().count())).collect();
    crate::media::nome_sicuro(&format!("{}{est}", base.trim_end_matches([' ', '.'])))
}

/// `nome`, o `nome (2)` se c'e' gia' (senza guardare le maiuscole).
fn unico(nome: String, usati: &mut HashSet<String>) -> String {
    let mut n = nome.clone();
    let mut i = 2;
    while !usati.insert(n.to_lowercase()) {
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

/// Legge un messaggio intero; `arrivo` vale come data se il messaggio non ne ha una sensata.
/// Un messaggio che non si capisce torna quasi vuoto: il file completo si salva lo stesso.
pub fn leggi(grezzo: &[u8], arrivo: i64) -> Letto {
    let mut l = Letto { data: arrivo, ..Default::default() };
    let Some(m) = MessageParser::new().parse(grezzo) else { return l };
    let radice = m.root();
    let h = radice.headers();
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

    let mut usati = HashSet::new();
    let mut interne: HashMap<String, String> = HashMap::new();
    let mut peso = 0usize;
    for p in radice.parts() {
        if p.is_multipart() || (p.is_text() && !p.is_attachment() && (p.in_text_body() || p.in_html_body())) {
            continue;
        }
        let tipo = if p.is_message() { "message/rfc822".to_string() } else { tipo(&p) };
        let dati = p.decoded().into_owned();
        let nome = p.attachment_name().map(riga).filter(|n| !n.is_empty()).or_else(|| {
            p.nested().map(|n| format!("{}.eml", n.headers().subject().map(riga).filter(|s| !s.is_empty()).unwrap_or_else(|| t("messaggio"))))
        });
        let nome = nome.unwrap_or_else(|| format!("{}{}", t("allegato"), estensione(&tipo)));
        let nome = unico(nome_corto(&nome, 90), &mut usati);
        if tipo.starts_with("image/") && peso.saturating_add(dati.len()) <= IMMAGINI_NELLA_PAGINA {
            peso += dati.len();
            let dentro = format!("data:{tipo};base64,{}", base64(&dati));
            if let Some(id) = p.content_id() {
                interne.insert(id.trim_matches(['<', '>']).to_string(), dentro.clone());
            }
            interne.insert(format!("parte:{}", p.id()), dentro);
        }
        l.allegati.push((nome, dati));
    }

    l.testo = radice.text_bodies().collect::<Vec<_>>().join("\n\n");
    if radice.html_body().any(|p| matches!(p.kind(), PartKind::Html)) {
        for p in radice.html_body() {
            if matches!(p.kind(), PartKind::Html) {
                l.html.push_str(&con_immagini(&p.text().unwrap_or_default(), &interne));
            } else if p.is_text() {
                let _ = write!(l.html, "<pre style=\"white-space:pre-wrap\">{}</pre>", protetto(&p.text().unwrap_or_default()));
            } else if let Some(d) = interne.get(&format!("parte:{}", p.id())) {
                let _ = write!(l.html, "<p><img src=\"{d}\" style=\"max-width:100%\"></p>");
            }
        }
    }
    l
}

/// Mette le immagini interne (`cid:…`) al posto dei loro richiami.
fn con_immagini(html: &str, interne: &HashMap<String, String>) -> String {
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
        if let Some(d) = interne.get(id).or_else(|| interne.get(&senza_percento(id))) {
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
main{max-width:1000px;margin:0 auto;padding:20px}h1{font-size:20px;margin:0 0 12px;overflow-wrap:anywhere}\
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
    let oggetto = if l.oggetto.is_empty() { t("(senza oggetto)") } else { l.oggetto.clone() };
    let mut c = format!("<h1>{}</h1>\n<table>", protetto(&oggetto));
    for (nome, valore) in [(t("Da"), &l.da), (t("A"), &l.a), (t("Cc"), &l.cc), (t("Data"), &data_leggibile(l.data))] {
        if !valore.is_empty() {
            let _ = write!(c, "<tr><th>{}</th><td>{}</td></tr>", protetto(&nome), protetto(valore));
        }
    }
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
    if l.html.is_empty() {
        let _ = write!(c, "<pre class=\"corpo\">{}</pre>", protetto(&l.testo));
    } else {
        // il messaggio sta in un documento a parte: le sue regole di stile non toccano la pagina
        let dentro = format!("<meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{REGOLE}\"><base target=\"_blank\">{}", l.html);
        let _ = write!(
            c,
            "<iframe sandbox=\"allow-popups allow-popups-to-escape-sandbox\" referrerpolicy=\"no-referrer\" srcdoc=\"{}\"></iframe>\n<p class=\"nota\">{}</p>",
            protetto(&dentro),
            protetto(&t("Le immagini su internet non si caricano: direbbero a chi scrive quando apri il messaggio."))
        );
    }
    pagina(&oggetto, &c)
}

/// Il messaggio in testo semplice, con l'intestazione.
pub fn in_testo(l: &Letto) -> String {
    let mut s = String::new();
    for (nome, valore) in [(t("Da"), &l.da), (t("A"), &l.a), (t("Cc"), &l.cc), (t("Data"), &data_leggibile(l.data)), (t("Oggetto"), &l.oggetto)] {
        if !valore.is_empty() {
            let _ = writeln!(s, "{nome}: {valore}");
        }
    }
    if !l.allegati.is_empty() {
        let nomi: Vec<&str> = l.allegati.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(s, "{}: {}", t("Allegati"), nomi.join(", "));
    }
    s.push('\n');
    s.push_str(&l.testo.replace("\r\n", "\n"));
    s.push('\n');
    s
}
