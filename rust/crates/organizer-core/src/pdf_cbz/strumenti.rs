// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Unire, dividere, ruotare i PDF e mettere o togliere la password (AES-256). Gli originali non
//! si toccano mai: ogni operazione scrive file nuovi, con un nome libero.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, LoadOptions, Object, ObjectId, Permissions, dictionary};

use crate::{sicuro, t, tf};

/// Gli attributi che una pagina puo' ereditare dall'albero: unendo vanno scritti sulla pagina.
const EREDITATI: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

fn errore(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn apri(p: &Path, password: Option<&str>) -> Result<Document, String> {
    crate::nuvola::permetti_lettura(p).map_err(errore)?;
    let dati = std::fs::read(p).map_err(errore)?;
    let doc = match password {
        Some(pw) => Document::load_mem_with_options(&dati, LoadOptions::with_password(pw))
            .map_err(|_| t("Password sbagliata o PDF non leggibile."))?,
        None => Document::load_mem(&dati).map_err(errore)?,
    };
    if password.is_none() && (doc.is_encrypted() || doc.was_encrypted()) {
        return Err(t("PDF protetto da password: prima togli la password."));
    }
    if doc.is_encrypted() {
        return Err(t("Password sbagliata o PDF non leggibile."));
    }
    Ok(doc)
}

/// Scrive accanto a `originale` (o dove dice `cartella`) con nome libero, passando da un provvisorio.
fn salva(doc: &mut Document, cartella: &Path, nome: &str) -> Result<PathBuf, String> {
    let finale = sicuro::nome_libero(&cartella.join(format!("{nome}.pdf")), None);
    let provvisorio = sicuro::nome_libero(&cartella.join(format!("{nome}.orgtmp.pdf")), None);
    let esito = doc.save(&provvisorio).map(|_| ()).map_err(errore).and_then(|()| std::fs::rename(&provvisorio, &finale).map_err(errore));
    if let Err(e) = esito {
        let _ = std::fs::remove_file(&provvisorio);
        return Err(e);
    }
    Ok(finale)
}

fn nome_di(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "pdf".into())
}

fn cartella_di(p: &Path) -> &Path {
    p.parent().unwrap_or_else(|| Path::new("."))
}

/// «1-3, 5, 8-» in numeri di pagina (da 1), nell'ordine delle pagine e senza doppioni.
pub fn pagine_scritte(testo: &str, quante: u32) -> Result<Vec<u32>, String> {
    let sbagliato = || tf("Pagine non valide: «{0}» (il PDF ne ha {1}). Scrivi per esempio 1-3, 5.", &[&testo.trim(), &quante]);
    let mut pagine = std::collections::BTreeSet::new();
    for pezzo in testo.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (da, a) = pezzo.split_once('-').unwrap_or((pezzo, pezzo));
        let numero = |s: &str, vuoto: u32| if s.trim().is_empty() { Ok(vuoto) } else { s.trim().parse::<u32>().map_err(|_| sbagliato()) };
        let (da, a) = (numero(da, 1)?, numero(a, quante)?);
        if da == 0 || da > a || a > quante {
            return Err(sbagliato());
        }
        pagine.extend(da..=a);
    }
    if pagine.is_empty() {
        return Err(sbagliato());
    }
    Ok(pagine.into_iter().collect())
}

/// Il valore di un attributo della pagina, risalendo l'albero.
fn ereditato(doc: &Document, pagina: ObjectId, chiave: &[u8]) -> Option<Object> {
    let mut nodo = doc.get_dictionary(pagina).ok()?;
    // un albero che gira in tondo non deve bloccare
    for _ in 0..256 {
        if let Ok(v) = nodo.get(chiave) {
            return Some(v.clone());
        }
        nodo = doc.get_dictionary(nodo.get(b"Parent").ok()?.as_reference().ok()?).ok()?;
    }
    None
}

/// Tutti i `file`, nell'ordine dato, in un PDF solo accanto al primo.
pub fn unisci(file: &[PathBuf]) -> Result<PathBuf, String> {
    let primo = file.first().filter(|_| file.len() > 1).ok_or_else(|| t("Per unire servono almeno due PDF."))?;
    let mut oggetti = BTreeMap::new();
    let mut pagine: Vec<ObjectId> = Vec::new();
    let mut prossimo = 1u32;
    for p in file {
        let mut doc = apri(p, None).map_err(|e| format!("{}: {e}", nome_di(p)))?;
        doc.renumber_objects_with(prossimo);
        prossimo = doc.max_id + 1;
        for id in doc.get_pages().into_values() {
            let eredi: Vec<(&[u8], Object)> =
                EREDITATI.iter().filter_map(|k| ereditato(&doc, id, k).map(|v| (*k, v))).collect();
            if let Ok(pagina) = doc.get_dictionary_mut(id) {
                for (k, v) in eredi {
                    pagina.set(k, v);
                }
            }
            pagine.push(id);
        }
        oggetti.append(&mut doc.objects);
    }
    let mut doc = Document::with_version("1.7");
    doc.objects = oggetti;
    doc.max_id = prossimo;
    let albero = doc.new_object_id();
    for id in &pagine {
        if let Ok(pagina) = doc.get_dictionary_mut(*id) {
            pagina.set("Parent", albero);
        }
    }
    let figli: Vec<Object> = pagine.iter().map(|id| Object::Reference(*id)).collect();
    let quante = i64::try_from(figli.len()).unwrap_or(i64::MAX);
    doc.objects.insert(albero, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => figli, "Count" => quante }));
    let radice = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => albero });
    doc.trailer.set("Root", radice);
    // i cataloghi e gli alberi vecchi non li punta piu' nessuno
    doc.prune_objects();
    doc.renumber_objects();
    doc.compress();
    salva(&mut doc, cartella_di(primo), &format!("{}_{}", nome_di(primo), t("unito")))
}

/// Le `pagine` scritte («1-3, 5») in un PDF nuovo; senza pagine, un PDF per ogni pagina in una
/// cartella con lo stesso nome.
pub fn dividi(p: &Path, pagine: &str) -> Result<Vec<PathBuf>, String> {
    let doc = apri(p, None)?;
    let quante = u32::try_from(doc.get_pages().len()).map_err(errore)?;
    let solo = |quali: &[u32]| {
        let mut nuovo = doc.clone();
        let via: Vec<u32> = (1..=quante).filter(|n| !quali.contains(n)).collect();
        nuovo.delete_pages(&via);
        nuovo.prune_objects();
        nuovo
    };
    if !pagine.trim().is_empty() {
        let quali = pagine_scritte(pagine, quante)?;
        return salva(&mut solo(&quali), cartella_di(p), &format!("{}_{}", nome_di(p), t("pagine"))).map(|f| vec![f]);
    }
    // una per pagina: un PDF di migliaia di pagine non deve riempire il disco per sbaglio
    if !(2..=2000).contains(&quante) {
        return Err(tf("Una pagina per file si fa da 2 a 2000 pagine: questo ne ha {0}.", &[&quante]));
    }
    let cartella = sicuro::nome_libero(&cartella_di(p).join(nome_di(p)), None);
    std::fs::create_dir(&cartella).map_err(errore)?;
    let cifre = quante.to_string().len();
    let pagina = |n: u32| salva(&mut solo(&[n]), &cartella, &format!("{}_{n:0cifre$}", nome_di(p)));
    // font e immagini in comune finiscono in ogni file: la prima pagina dice quanto peseranno tutti
    let prima = pagina(1)?;
    let serve = std::fs::metadata(&prima).map_or(0, |m| m.len()).saturating_mul(u64::from(quante));
    if crate::archivi::spazio_libero(&cartella).is_ok_and(|libero| libero < serve) {
        let _ = std::fs::remove_file(&prima);
        let _ = std::fs::remove_dir(&cartella);
        return Err(t("Spazio libero insufficiente per fare un file per pagina."));
    }
    std::iter::once(Ok(prima)).chain((2..=quante).map(pagina)).collect()
}

/// Ruota di `gradi` (90, 180, 270) in senso orario le `pagine` scritte, o tutte.
pub fn ruota(p: &Path, gradi: i64, pagine: &str) -> Result<PathBuf, String> {
    let mut doc = apri(p, None)?;
    let tutte = doc.get_pages();
    let quante = u32::try_from(tutte.len()).map_err(errore)?;
    let quali = if pagine.trim().is_empty() { (1..=quante).collect() } else { pagine_scritte(pagine, quante)? };
    for n in quali {
        let Some(id) = tutte.get(&n).copied() else { continue };
        let prima = ereditato(&doc, id, b"Rotate").and_then(|v| v.as_i64().ok()).unwrap_or(0);
        doc.get_dictionary_mut(id).map_err(errore)?.set("Rotate", (prima + gradi).rem_euclid(360));
    }
    salva(&mut doc, cartella_di(p), &format!("{}_{}", nome_di(p), t("ruotato")))
}

/// Una copia che si apre solo con `password` (AES-256, PDF 2.0).
pub fn proteggi(p: &Path, password: &str) -> Result<PathBuf, String> {
    if password.is_empty() {
        return Err(t("Scrivi la password."));
    }
    let mut doc = apri(p, None)?;
    let mut chiave = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut chiave).map_err(errore)?;
    let filtro: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let stato = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filtro)]),
        file_encryption_key: &chiave,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: password,
        user_password: password,
        permissions: Permissions::all(),
    })
    .map_err(errore)?;
    doc.encrypt(&stato).map_err(errore)?;
    salva(&mut doc, cartella_di(p), &format!("{}_{}", nome_di(p), t("protetto")))
}

/// Una copia senza password; serve saperla.
pub fn sblocca(p: &Path, password: &str) -> Result<PathBuf, String> {
    let dati = std::fs::read(p).map_err(errore)?;
    if Document::load_mem(&dati).is_ok_and(|d| !d.is_encrypted() && !d.was_encrypted()) {
        return Err(t("Questo PDF non ha la password."));
    }
    let mut doc = apri(p, Some(password))?;
    doc.trailer.remove(b"Encrypt");
    doc.encryption_state = None;
    salva(&mut doc, cartella_di(p), &format!("{}_{}", nome_di(p), t("senza password")))
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;
    use lopdf::content::{Content, Operation};
    use lopdf::{Stream, StringFormat};

    fn documento(dove: &Path, testi: &[&str]) {
        let mut doc = Document::with_version("1.7");
        let albero = doc.new_object_id();
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
        let risorse = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let figli: Vec<Object> = testi
            .iter()
            .map(|t| {
                let c = Content {
                    operations: vec![
                        Operation::new("BT", vec![]),
                        Operation::new("Tf", vec!["F1".into(), 12.into()]),
                        Operation::new("Tj", vec![Object::String(t.as_bytes().to_vec(), StringFormat::Literal)]),
                        Operation::new("ET", vec![]),
                    ],
                };
                let flusso = doc.add_object(Stream::new(dictionary! {}, c.encode().unwrap()));
                doc.add_object(dictionary! { "Type" => "Page", "Parent" => albero, "Contents" => flusso }).into()
            })
            .collect();
        let n = figli.len() as i64;
        // risorse e formato stanno sull'albero: unendo vanno ereditati
        doc.objects.insert(
            albero,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => figli, "Count" => n, "Resources" => risorse, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] }),
        );
        let radice = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => albero });
        doc.trailer.set("Root", radice);
        doc.save(dove).unwrap();
    }

    fn testi(p: &Path, password: Option<&str>) -> Vec<String> {
        let doc = apri(p, password).unwrap();
        doc.get_pages().keys().map(|n| doc.extract_text(&[*n]).unwrap().trim().to_string()).collect()
    }

    #[test]
    fn unire_dividere_ruotare() {
        let p = Prova::nuova();
        documento(&p.d.join("a.pdf"), &["uno", "due"]);
        documento(&p.d.join("b.pdf"), &["tre"]);
        let unito = unisci(&[p.d.join("a.pdf"), p.d.join("b.pdf")]).unwrap();
        assert_eq!(testi(&unito, None), ["uno", "due", "tre"]);
        let doc = apri(&unito, None).unwrap();
        for id in doc.get_pages().into_values() {
            assert!(ereditato(&doc, id, b"MediaBox").is_some() && ereditato(&doc, id, b"Resources").is_some());
        }
        let scelte = dividi(&unito, "3, 1").unwrap();
        assert_eq!(testi(&scelte[0], None), ["uno", "tre"]);
        let singole = dividi(&unito, "").unwrap();
        assert_eq!(singole.len(), 3);
        assert_eq!(testi(&singole[1], None), ["due"]);
        assert!(dividi(&unito, "4").is_err() && dividi(&unito, "2-1").is_err() && dividi(&unito, "x").is_err());
        let girato = ruota(&unito, 90, "2").unwrap();
        let doc = apri(&girato, None).unwrap();
        let angoli: Vec<i64> = doc
            .get_pages()
            .into_values()
            .map(|id| ereditato(&doc, id, b"Rotate").and_then(|v| v.as_i64().ok()).unwrap_or(0))
            .collect();
        assert_eq!(angoli, [0, 90, 0]);
        assert!(unisci(&[p.d.join("a.pdf")]).is_err());
    }

    #[test]
    fn password_messa_e_tolta() {
        let p = Prova::nuova();
        documento(&p.d.join("a.pdf"), &["segreto"]);
        let chiuso = proteggi(&p.d.join("a.pdf"), "parola-è").unwrap();
        assert!(!std::fs::read(&chiuso).unwrap().windows(7).any(|w| w == b"segreto"));
        assert!(dividi(&chiuso, "1").is_err());
        assert!(sblocca(&chiuso, "sbagliata").is_err());
        let aperto = sblocca(&chiuso, "parola-è").unwrap();
        assert_eq!(testi(&aperto, None), ["segreto"]);
        assert!(sblocca(&aperto, "parola-è").is_err() && proteggi(&aperto, "").is_err());
    }
}
