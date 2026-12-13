// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Libreria musicale: trova i brani a cui mancano artista, album, titolo, traccia, anno o
//! copertina, propone come completarli e poi li mette in ordine per Artista/Album.
//!
//! Da dove vengono le proposte, nell'ordine: i tag degli altri brani della stessa cartella, i nomi
//! di file e cartelle, e (solo se chiesto) MusicBrainz e Cover Art Archive. Mai sovrascrivere un
//! dato che c'e' gia': si riempiono solo i vuoti. Si scrive con `tag::applica`, quindi tutto si
//! rimette com'era dal Registro.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::base::{Avanzamento, Errore, Esito, Ferma, nome, radice};
use crate::copertina::{self, Copertina};
use crate::raccolte::{self, Elemento};
use crate::tag::{self, Modifica};
use crate::{online, t};

/// I campi guardati.
const CAMPI: [&str; 5] = ["artist", "album", "title", "tracknumber", "date"];
/// Copertine in una cartella, come le cercano i lettori.
const COPERTINE: [&str; 6] = ["cover.jpg", "folder.jpg", "front.jpg", "cover.png", "folder.png", "front.png"];

/// Un brano con qualcosa che manca.
#[derive(Debug, Clone, PartialEq)]
pub struct Brano {
    pub file: PathBuf,
    /// i nomi (gia' tradotti) di quello che manca
    pub manca: Vec<String>,
    /// cosa si scriverebbe; `None` = non si e' trovato niente
    pub proposta: Option<Modifica>,
}

/// Quello che si legge di un brano.
struct Letto {
    file: PathBuf,
    tag: BTreeMap<String, String>,
    copertina: bool,
}

impl Letto {
    fn campo(&self, k: &str) -> &str {
        self.tag.get(k).map_or("", |s| s.trim())
    }
}

/// «01 - Titolo», «01. Titolo», «1-03 Titolo», «Artista - Titolo»: (traccia, titolo).
fn da_nome(nome: &str) -> (Option<u32>, String) {
    let pulito = nome.replace('_', " ");
    let s = pulito.trim();
    let cifre = s.chars().take_while(char::is_ascii_digit).count();
    let (mut numero, mut resto) = (None, s);
    if (1..=3).contains(&cifre) {
        let (n, dopo) = s.split_at(cifre);
        let dopo_pulito = dopo.trim_start_matches([' ', '-', '.', ')']);
        // «99 Luftballons» e' un titolo: serve un segno dopo il numero, o uno zero davanti
        let segno = dopo.trim_start().starts_with(['-', '.', ')']) || n.starts_with('0');
        if segno && !dopo_pulito.is_empty() {
            numero = n.parse().ok().filter(|n| *n > 0);
            resto = dopo_pulito;
        }
    }
    let titolo = resto.rsplit(" - ").next().unwrap_or(resto).trim();
    (numero, titolo.to_string())
}

/// «Artista - Album (1999)» o la cartella sopra: (artista, album, anno).
fn da_cartella(c: &Path, radice_libreria: &Path) -> (String, String, String) {
    if c == radice_libreria {
        return Default::default();
    }
    let mut n = nome(c);
    let mut anno = String::new();
    for (apre, chiude) in [('(', ')'), ('[', ']')] {
        if let Some((prima, dentro)) = n.rsplit_once(apre).map(|(p, d)| (p.trim().to_string(), d.trim().to_string()))
            && let Some(a) = dentro.strip_suffix(chiude)
            && a.len() == 4
            && a.chars().all(|c| c.is_ascii_digit())
            && !prima.is_empty()
        {
            anno = a.to_string();
            n = prima;
        }
    }
    if let Some((artista, album)) = n.split_once(" - ") {
        return (artista.trim().into(), album.trim().into(), anno);
    }
    let sopra = c.parent().filter(|s| *s != radice_libreria && s.starts_with(radice_libreria));
    (sopra.map(nome).unwrap_or_default(), n, anno)
}

/// Il valore su cui sono d'accordo i brani della cartella: tutti quelli che ne hanno uno, e devono
/// essere almeno la meta' (un brano solo non puo' dare il suo album a duecento altri).
fn comune(v: &[Letto], k: &str) -> Option<String> {
    let valori: Vec<&str> = v.iter().map(|l| l.campo(k)).filter(|s| !s.is_empty()).collect();
    let primo = *valori.first()?;
    (valori.len() * 2 >= v.len() && valori.iter().all(|x| *x == primo)).then(|| primo.to_string())
}

/// Parole senza maiuscole ne' segni: per dire se due titoli sono lo stesso.
fn confronto(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Cosa dice la rete di un album.
#[derive(Default)]
struct DallaRete {
    anno: String,
    copertina: Option<Copertina>,
}

/// Cerca l'album: vale solo se artista e titolo sono proprio quelli (niente «quasi»).
fn cerca_album(artista: &str, album: &str, serve_copertina: bool) -> Esito<DallaRete> {
    let mut e = Elemento::nuovo(Path::new("x.mp3"), "musica");
    (e.autore, e.album) = (artista.into(), album.into());
    let trovati = online::cerca(&e)?;
    let stesso = trovati
        .iter()
        .find(|c| confronto(&c.titolo) == confronto(album) && confronto(&c.autore) == confronto(artista));
    let Some(c) = stesso else { return Ok(DallaRete::default()) };
    let mut r = DallaRete { anno: c.anno.clone(), copertina: None };
    let id_buono = c.id.len() == 36 && c.id.chars().all(|x| x.is_ascii_hexdigit() || x == '-');
    if serve_copertina && id_buono {
        // un album senza copertina su Cover Art Archive risponde 404: non e' un errore
        if let Ok(dati) = online::scarica(&format!("https://coverartarchive.org/release-group/{}/front-500", c.id), None) {
            r.copertina = immagine(dati);
        }
    }
    Ok(r)
}

fn immagine(dati: Vec<u8>) -> Option<Copertina> {
    let mime = if dati.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if dati.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        return None;
    };
    Some(vec![(mime.to_string(), dati)])
}

/// Guarda tutta la musica della cartella e propone come completarla. Ritorna (brani guardati, quelli
/// incompleti, problemi della rete: uno per tipo).
pub fn controlla(
    cartella: &Path,
    dalla_rete: bool,
    ferma: &Ferma,
    avanzamento: Avanzamento,
) -> Esito<(usize, Vec<Brano>, Vec<String>)> {
    let file = raccolte::elenco(cartella, "musica", true);
    let quanti = file.len();
    let mut per_cartella: BTreeMap<PathBuf, Vec<Letto>> = BTreeMap::new();
    let mut problemi: Vec<String> = Vec::new();
    for (i, f) in file.iter().enumerate() {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if let Ok(tag) = tag::leggi(f) {
            let copertina = copertina::leggi(f).map_or(true, |c| !c.is_empty()); // illeggibile: non si tocca
            let c = f.parent().unwrap_or(Path::new("")).to_path_buf();
            per_cartella.entry(c).or_default().push(Letto { file: f.clone(), tag, copertina });
        }
        if let Some(a) = avanzamento {
            a(i + 1, quanti);
        }
    }
    let mut out = Vec::new();
    for (c, brani) in &per_cartella {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        out.extend(una_cartella(c, brani, cartella, dalla_rete, &mut problemi));
    }
    Ok((quanti, out, problemi))
}

fn una_cartella(c: &Path, brani: &[Letto], base: &Path, dalla_rete: bool, problemi: &mut Vec<String>) -> Vec<Brano> {
    let (artista_c, album_c, anno_c) = da_cartella(c, base);
    // l'artista di tutti vale solo se l'album e' uno: una cartella mista non si riempie a caso
    let album = comune(brani, "album");
    let artista = comune(brani, "albumartist").or_else(|| comune(brani, "artist"));
    let mista = album.is_none() && brani.iter().any(|b| !b.campo("album").is_empty());
    let proposto = |comune: Option<String>, cartella: String| -> String {
        if mista { String::new() } else { comune.unwrap_or(cartella) }
    };
    let artista_vero = proposto(artista, artista_c);
    let album_vero = proposto(album, album_c);
    let anno_vero = proposto(comune(brani, "date"), anno_c);
    let serve_copertina = brani.iter().any(|b| !b.copertina);
    let mut copertina_vera = COPERTINE
        .iter()
        .map(|n| c.join(n))
        .filter(|p| !mista && serve_copertina && p.is_file())
        .find_map(|p| copertina::carica_immagine(&p).ok())
        .map(|x| vec![x]);
    let mut anno_vero = anno_vero;
    let serve_anno = anno_vero.is_empty() && brani.iter().any(|b| b.campo("date").is_empty());
    if dalla_rete
        && !artista_vero.is_empty()
        && !album_vero.is_empty()
        && (serve_anno || (serve_copertina && copertina_vera.is_none()))
    {
        match cerca_album(&artista_vero, &album_vero, serve_copertina && copertina_vera.is_none()) {
            Ok(r) => {
                if anno_vero.is_empty() {
                    anno_vero = r.anno;
                }
                copertina_vera = copertina_vera.or(r.copertina);
            }
            Err(e) => {
                let e = e.to_string();
                if !problemi.contains(&e) {
                    problemi.push(e);
                }
            }
        }
    }
    let mut out = Vec::new();
    for b in brani {
        let mut manca: Vec<String> =
            CAMPI.iter().filter(|k| b.campo(k).is_empty()).map(|k| tag::etichetta(k)).collect();
        if !b.copertina {
            manca.push(t("Copertina"));
        }
        if manca.is_empty() {
            continue;
        }
        let (traccia, titolo) = da_nome(&radice(&b.file));
        let mut cambi: Vec<(String, Option<String>)> = Vec::new();
        for (k, v) in [
            ("artist", artista_vero.clone()),
            ("album", album_vero.clone()),
            ("title", titolo),
            ("tracknumber", traccia.map(|n| n.to_string()).unwrap_or_default()),
            ("date", anno_vero.clone()),
        ] {
            // stesso controllo della sezione Tag: un valore che non passa non si propone
            if b.campo(k).is_empty()
                && let Ok(Some(v)) = tag::pulisci(k, &v)
                && !v.trim().is_empty()
            {
                cambi.push((k.to_string(), Some(v)));
            }
        }
        let nuova = if b.copertina { None } else { copertina_vera.clone() };
        let proposta = (!cambi.is_empty() || nuova.is_some()).then(|| Modifica {
            file: b.file.clone(),
            prima: b.tag.clone(),
            cambi,
            copertina: nuova,
            copertina_prima: Vec::new(),
        });
        out.push(Brano { file: b.file.clone(), manca, proposta });
    }
    out
}

#[cfg(test)]
mod prove {
    use std::sync::Arc;

    use super::*;
    use crate::prova::Prova;

    #[test]
    fn i_nomi_si_capiscono() {
        assert_eq!(da_nome("01 - Volare"), (Some(1), "Volare".into()));
        assert_eq!(da_nome("12. Caruso"), (Some(12), "Caruso".into()));
        assert_eq!(da_nome("07_Azzurro"), (Some(7), "Azzurro".into()));
        assert_eq!(da_nome("99 Luftballons"), (None, "99 Luftballons".into()));
        assert_eq!(da_nome("Mina - Se telefonando"), (None, "Se telefonando".into()));
        assert_eq!(da_nome("03"), (None, "03".into()));
        let b = Path::new("/m");
        assert_eq!(da_cartella(Path::new("/m/Mina - Attila (1979)"), b), ("Mina".into(), "Attila".into(), "1979".into()));
        assert_eq!(da_cartella(Path::new("/m/Mina/Attila [1979]"), b), ("Mina".into(), "Attila".into(), "1979".into()));
        assert_eq!(da_cartella(Path::new("/m/Varie"), b), (String::new(), "Varie".into(), String::new()));
        assert_eq!(da_cartella(b, b), Default::default());
        assert_eq!(confronto("Così è (Live)"), confronto("cosi\u{300} è live").replace('\u{300}', "").replace("cosi", "così"));
    }

    fn letto(file: &str, tag: &[(&str, &str)], copertina: bool) -> Letto {
        Letto {
            file: PathBuf::from(file),
            tag: tag.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            copertina,
        }
    }

    #[test]
    fn riempie_solo_i_vuoti() {
        let p = Prova::nuova();
        let c = p.d.join("Mina - Attila (1979)");
        let brani = [
            letto("01 - Anima nera.mp3", &[("artist", "Mina"), ("album", "Attila"), ("title", "Mio"), ("tracknumber", "1"), ("date", "1979")], true),
            letto("02 - Il vento.mp3", &[("album", "Attila")], false),
        ];
        let v = una_cartella(&c, &brani, &p.d, false, &mut Vec::new());
        assert_eq!(v.len(), 1); // il primo e' completo
        assert_eq!(v[0].manca.len(), 5);
        let m = v[0].proposta.as_ref().unwrap();
        let cambi: BTreeMap<&str, &str> = m.cambi.iter().map(|(k, v)| (k.as_str(), v.as_deref().unwrap())).collect();
        assert_eq!(cambi, BTreeMap::from([("artist", "Mina"), ("title", "Il vento"), ("tracknumber", "2"), ("date", "1979")]));
        assert!(m.copertina.is_none());
        // brani sciolti e uno solo con i dati: agli altri non si da' il suo album
        let sciolti = [letto("a.mp3", &[("album", "X"), ("artist", "Y")], true), letto("b.mp3", &[], true), letto("c.mp3", &[], true)];
        for b in una_cartella(&p.d, &sciolti, &p.d, false, &mut Vec::new()) {
            assert!(b.proposta.unwrap().cambi.iter().all(|(k, _)| k == "title"));
        }
        // due album diversi nella stessa cartella: niente artista o album indovinati
        let miste = [letto("a.mp3", &[("album", "X")], true), letto("b.mp3", &[("album", "Y")], true)];
        for b in una_cartella(&c, &miste, &p.d, false, &mut Vec::new()) {
            assert!(b.proposta.unwrap().cambi.iter().all(|(k, _)| k == "title"));
        }
    }

    #[test]
    fn dalla_rete_solo_se_e_proprio_quell_album() {
        let p = Prova::nuova();
        let id = "00000000-0000-4000-8000-000000000001";
        p.innesta::<crate::rete::ScaricaFinto>(
            "rete.scarica",
            Arc::new(move |r: &crate::rete::Richiesta| {
                if r.url.contains("coverartarchive") {
                    return Ok(b"\xff\xd8\xff finta".to_vec());
                }
                Ok(serde_json::json!({"release-groups":[
                    {"id":"altro","title":"Attila 2","artist-credit":[{"name":"Mina"}],"first-release-date":"1999"},
                    {"id":id,"title":"ATTILA","artist-credit":[{"name":"Mina"}],"first-release-date":"1979-10-01"}]})
                .to_string()
                .into_bytes())
            }),
        );
        let r = cerca_album("Mina", "Attila", true).unwrap();
        assert_eq!(r.anno, "1979");
        assert_eq!(r.copertina.unwrap()[0].0, "image/jpeg");
        let r = cerca_album("Mina", "Salomè", true).unwrap();
        assert!(r.anno.is_empty() && r.copertina.is_none());
        assert!(immagine(b"<html>".to_vec()).is_none());
    }

    #[test]
    fn cartella_vuota_e_file_rotti() {
        let p = Prova::nuova();
        p.file("x/rotto.mp3", "non e' musica");
        let (quanti, v, problemi) = controlla(&p.d, false, &Ferma::nuovo(), None).unwrap();
        assert_eq!((quanti, problemi.len()), (1, 0));
        assert!(v.len() <= 1);
    }
}
