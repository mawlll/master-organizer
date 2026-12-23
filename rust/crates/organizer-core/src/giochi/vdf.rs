// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I file di testo di Steam (`.vdf`, `.acf`): `"chiave" "valore"` e `"chiave" { ... }`. Un file rotto o
//! troncato da' quello che si e' capito fin li'.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Piu' grande di cosi' non e' uno di questi file.
const TETTO: u64 = 16 * 1024 * 1024;
const PROFONDITA: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Valore {
    Testo(String),
    Gruppo(Vec<(String, Valore)>),
}

impl Valore {
    /// Il valore con questa chiave (maiuscole e minuscole uguali, come fa Steam).
    pub fn di(&self, chiave: &str) -> Option<&Valore> {
        match self {
            Valore::Gruppo(v) => v.iter().find(|(k, _)| k.eq_ignore_ascii_case(chiave)).map(|(_, x)| x),
            Valore::Testo(_) => None,
        }
    }

    pub fn testo(&self, chiave: &str) -> &str {
        match self.di(chiave) {
            Some(Valore::Testo(s)) => s,
            _ => "",
        }
    }

    pub fn voci(&self) -> &[(String, Valore)] {
        match self {
            Valore::Gruppo(v) => v,
            Valore::Testo(_) => &[],
        }
    }
}

enum Pezzo {
    Parola(String),
    Apre,
    Chiude,
}

struct Pezzi<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Iterator for Pezzi<'_> {
    type Item = Pezzo;

    fn next(&mut self) -> Option<Pezzo> {
        loop {
            match self.0.next()? {
                '{' => return Some(Pezzo::Apre),
                '}' => return Some(Pezzo::Chiude),
                // un commento, fino a fine riga
                '/' if self.0.peek() == Some(&'/') => while self.0.next().is_some_and(|c| c != '\n') {},
                '"' => {
                    let mut s = String::new();
                    while let Some(c) = self.0.next() {
                        match c {
                            '"' => break,
                            '\\' => match self.0.next() {
                                Some('n') => s.push('\n'),
                                Some('t') => s.push('\t'),
                                Some(x) => s.push(x),
                                None => {}
                            },
                            _ => s.push(c),
                        }
                    }
                    return Some(Pezzo::Parola(s));
                }
                c if c.is_whitespace() => {}
                c => {
                    let mut s = String::from(c);
                    while let Some(c) = self.0.next_if(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '"')) {
                        s.push(c);
                    }
                    return Some(Pezzo::Parola(s));
                }
            }
        }
    }
}

fn gruppo(pezzi: &mut Pezzi, livello: usize) -> Vec<(String, Valore)> {
    let mut out = Vec::new();
    let mut chiave: Option<String> = None;
    while let Some(p) = pezzi.next() {
        match p {
            Pezzo::Chiude => break,
            Pezzo::Parola(s) => match chiave.take() {
                None => chiave = Some(s),
                Some(k) => out.push((k, Valore::Testo(s))),
            },
            // troppo annidato: non e' un file di Steam
            Pezzo::Apre if livello >= PROFONDITA => break,
            Pezzo::Apre => out.push((chiave.take().unwrap_or_default(), Valore::Gruppo(gruppo(pezzi, livello + 1)))),
        }
    }
    out
}

pub fn analizza(testo: &str) -> Valore {
    Valore::Gruppo(gruppo(&mut Pezzi(testo.trim_start_matches('\u{feff}').chars().peekable()), 0))
}

/// Il file; `None` se manca, e' troppo grande o non si legge.
pub fn leggi(file: &Path) -> Option<Valore> {
    let m = std::fs::metadata(file).ok().filter(|m| m.is_file() && m.len() <= TETTO)?;
    let mut byte = Vec::with_capacity(usize::try_from(m.len()).unwrap_or(0));
    File::open(file).ok()?.take(TETTO).read_to_end(&mut byte).ok()?;
    Some(analizza(&String::from_utf8_lossy(&byte)))
}

#[cfg(test)]
mod prove {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn coppie_gruppi_e_barre_raddoppiate() {
        let v = analizza("\"AppState\"\r\n{\r\n\t\"appid\"\t\t\"730\"\r\n\t\"name\" \"Una \\\"prova\\\"\"\r\n\t// commento\r\n\t\"p\" \"D:\\\\Giochi\"\r\n\t\"apps\" { \"1\" \"2\" }\r\n\tnudo 5\r\n}\r\n");
        let a = v.di("appstate").unwrap();
        assert_eq!((a.testo("appid"), a.testo("name"), a.testo("p"), a.testo("nudo")), ("730", "Una \"prova\"", "D:\\Giochi", "5"));
        assert_eq!(a.di("apps").unwrap().voci().len(), 1);
        assert_eq!(a.testo("apps"), "", "un gruppo non e' un testo");
        assert_eq!(a.testo("manca"), "");
    }

    #[test]
    fn troncato_o_assurdo_non_ferma() {
        assert_eq!(analizza("\"A\" { \"b\" \"c\" \"d").di("A").unwrap().testo("b"), "c");
        assert!(analizza("").voci().is_empty());
        assert!(analizza("}}}} \"a\"").voci().is_empty());
        let _ = analizza(&"{".repeat(100_000));
        assert!(leggi(Path::new("non c'e'.vdf")).is_none());
    }
}
