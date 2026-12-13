// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cartella protetta: una cartella chiusa in uno zip con password (AES a 256 bit), che si riapre
//! da qui o con 7-Zip e gli altri programmi che leggono gli zip cifrati.
//!
//! - La password non si salva da nessuna parte e non si puo' recuperare.
//! - Uno zip cifrato mostra comunque i NOMI dei file: con `nascondi_nomi` la cartella va in uno
//!   zip dentro lo zip, e da fuori si vede solo «contenuto.zip».
//! - La cartella originale va nel Cestino solo se chiesto, e solo dopo che l'archivio e' stato
//!   riletto tutto con la password. Nel Cestino i file restano leggibili finche' non si svuota.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::archivi::{
    self, Pulisci, dai_nome, dentro, errore_zip, nome_cartella, parti, provvisorio, rifiutato, riempi, scrivi, tetto,
    togli_albero,
};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro;

/// Lunghezza minima della password: piu' corta, si indovina a tentativi.
pub const MINIMO: usize = 8;
/// Il nome dello zip dentro lo zip.
const DENTRO: &str = "contenuto.zip";

/// Controlla la password scritta due volte.
pub fn password_buona(password: &str, ripetuta: &str) -> Esito<()> {
    if password.chars().count() < MINIMO {
        return Err(Errore::valore(tf("La password deve avere almeno {0} caratteri.", &[&MINIMO])));
    }
    if password != ripetuta {
        return Err(Errore::valore(t("Le due password non sono uguali.")));
    }
    Ok(())
}

fn togli_nostro(p: &Path) {
    let _ = sicuro::togli_nostro(p);
}

/// Chiude la cartella in «nome.zip» accanto, con la password. Ritorna (zip, file dentro).
pub fn proteggi(
    cartella: &Path,
    password: &str,
    nascondi_nomi: bool,
    cestina: bool,
    ferma: Option<&Ferma>,
) -> Esito<(PathBuf, usize)> {
    password_buona(password, password)?;
    if !cartella.is_dir() || sicuro::collegamento(cartella) || crate::spazio::disco::intoccabile(cartella) {
        return Err(Errore::valore(tf("questa cartella non si può proteggere: {0}", &[&cartella.display()])));
    }
    // un nome che «Riapri» rifiuterebbe (su Linux e Mac «1: appunti» o «a\\b») si scopre adesso, non
    // quando la cartella di partenza non c'e' piu'
    for f in sicuro::tutti(cartella, true, None) {
        let rel = f.strip_prefix(cartella).unwrap_or(&f).components().map(|c| c.as_os_str().to_string_lossy());
        let rel: Vec<String> = rel.map(std::borrow::Cow::into_owned).collect();
        if parti(&rel.join("/")).ok().as_ref() != Some(&rel) {
            return Err(Errore::valore(tf("questa cartella non si può proteggere: {0}", &[&f.display()])));
        }
    }
    let su = cartella.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = provvisorio(su, ".zip");
    let file = File::options().write(true).create_new(true).open(&tmp)?;
    let _pulisci = Pulisci(tmp.clone(), togli_nostro);
    let mut saltati = Vec::new();
    let mut z = ZipWriter::new(BufWriter::new(file));
    let compressi = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let n = if nascondi_nomi {
        // dentro e' gia' compresso: fuori basta cifrare. zip64 sempre: la misura non si sa prima
        let fuori = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true)
            .with_aes_encryption(AesMode::Aes256, password);
        z.start_file(DENTRO, fuori).map_err(errore_zip)?;
        let mut interno = ZipWriter::new_stream(&mut z);
        let n = riempi(&mut interno, cartella, compressi, &mut saltati, ferma)?;
        interno.finish().map_err(errore_zip)?;
        n
    } else {
        riempi(&mut z, cartella, compressi.with_aes_encryption(AesMode::Aes256, password), &mut saltati, ferma)?
    };
    let mut scrittore = z.finish().map_err(errore_zip)?;
    scrittore.flush()?;
    scrittore.get_ref().sync_all()?;
    drop(scrittore);
    if !saltati.is_empty() {
        return Err(Errore::valore(tf(
            "{0} elementi non letti o collegamenti: archivio non completo, non creato",
            &[&saltati.len()],
        )));
    }
    let attesi = if nascondi_nomi { 1 } else { n };
    if controlla(&tmp, password, ferma)? != attesi {
        return Err(Errore::esecuzione(t("lo zip appena scritto non supera il controllo")));
    }
    let nome = format!("{}.zip", crate::base::nome(cartella));
    let finale = dai_nome(&tmp, &su.join(nome))?;
    if cestina {
        sicuro::giro_cestino(&tf("cartella protetta: {0}", &[&crate::base::nome(cartella)]), || {
            sicuro::cestino(cartella, true)
        })
        .map_err(|e| {
            Errore::esecuzione(tf("archivio creato, ma la cartella originale è rimasta al suo posto: {0}", &[&e]))
        })?;
    }
    Ok((finale, n))
}

fn apri_archivio(p: &Path) -> Esito<ZipArchive<BufReader<File>>> {
    crate::nuvola::permetti_lettura(p)?;
    ZipArchive::new(BufReader::new(File::open(p)?)).map_err(errore_zip)
}

fn sbagliata(e: zip::result::ZipError) -> Errore {
    match e {
        zip::result::ZipError::InvalidPassword => Errore::valore(t("Password sbagliata.")),
        altro => errore_zip(altro),
    }
}

/// Rilegge ogni file con la password (la firma di ognuno dev'essere giusta). Ritorna quanti sono.
fn controlla(p: &Path, password: &str, ferma: Option<&Ferma>) -> Esito<usize> {
    let mut z = apri_archivio(p)?;
    let mut n = 0usize;
    for i in 0..z.len() {
        if ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let mut f = z.by_index_decrypt(i, password.as_bytes()).map_err(sbagliata)?;
        if f.is_dir() {
            continue;
        }
        if !f.encrypted() || io::copy(&mut f, &mut io::sink()).is_err() {
            return Ok(0);
        }
        n += 1;
    }
    Ok(n)
}

/// Riapre un archivio protetto in una cartella nuova accanto. Ritorna (cartella, file).
pub fn apri(p: &Path, password: &str, ferma: Option<&Ferma>) -> Esito<(PathBuf, usize)> {
    let mut z = apri_archivio(p)?;
    let mut byte = 0u64;
    let mut cifrato = false;
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(errore_zip)?;
        byte = byte.saturating_add(f.size());
        cifrato |= f.encrypted();
    }
    if !cifrato {
        return Err(rifiutato(t("questo archivio non ha password: aprilo da Archivi")));
    }
    let cartella = p.parent().filter(|c| !c.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let voluto = cartella.join(nome_cartella(p));
    let mut resto = tetto(byte, cartella)?;
    if z.len() == 1 && z.name_for_index(0).is_some_and(|n| n.is_ok_and(|n| n == DENTRO)) {
        // nomi nascosti: prima fuori lo zip interno (provvisorio, tolto subito), poi i file
        let interno = provvisorio(cartella, ".zip");
        let _pulisci = Pulisci(interno.clone(), togli_nostro);
        {
            let mut f = z.by_index_decrypt(0, password.as_bytes()).map_err(sbagliata)?;
            scrivi(&mut f, &interno, &mut resto, ferma)?;
        }
        let (estratta, n) = archivi::estrai(&interno, ferma)?;
        return Ok((dai_nome(&estratta, &voluto)?, n));
    }
    let tmp = provvisorio(cartella, "");
    fs::create_dir(&tmp)?;
    let _pulisci = Pulisci(tmp.clone(), togli_albero);
    let mut n = 0usize;
    for i in 0..z.len() {
        let mut f = z.by_index_decrypt(i, password.as_bytes()).map_err(sbagliata)?;
        if f.is_symlink() {
            continue;
        }
        let nome = f.name().map_err(errore_zip)?.into_owned();
        if f.is_dir() {
            fs::create_dir_all(dentro(&tmp, &parti(&nome)?)?)?; // le cartelle vuote
            continue;
        }
        let dest = dentro(&tmp, &parti(&nome)?)?;
        scrivi(&mut f, &dest, &mut resto, ferma)?;
        n += 1;
    }
    Ok((dai_nome(&tmp, &voluto)?, n))
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    const PW: &str = "cavallo-batteria-graffetta-àè";

    fn cartella(p: &Prova) -> PathBuf {
        p.file("Segreti/uno.txt", "ciao segreto");
        p.file("Segreti/sotto/due è.txt", &"abc".repeat(50_000));
        fs::create_dir_all(p.d.join("Segreti/vuota/dentro")).unwrap();
        p.d.join("Segreti")
    }

    #[cfg(unix)]
    #[test]
    fn un_nome_che_non_si_riaprirebbe_ferma_tutto() {
        for nome in ["1: appunti.txt", "a\\b.txt"] {
            let p = Prova::nuova();
            let c = cartella(&p);
            fs::write(c.join(nome), "x").unwrap();
            assert!(proteggi(&c, PW, true, true, None).is_err());
            assert!(c.is_dir());
        }
    }

    #[test]
    fn protegge_riapre_e_rifiuta_la_password_sbagliata() {
        for nascondi in [false, true] {
            let p = Prova::nuova();
            let c = cartella(&p);
            let (zip, n) = proteggi(&c, PW, nascondi, false, None).unwrap();
            assert_eq!((n, crate::base::nome(&zip).as_str()), (2, "Segreti.zip"));
            assert!(c.is_dir());
            let dati = fs::read(&zip).unwrap();
            let ha = |s: &[u8]| dati.windows(s.len()).any(|w| w == s);
            assert!(!ha(b"ciao segreto"));
            assert_eq!(ha(b"uno.txt"), !nascondi); // i nomi si vedono solo se non nascosti
            assert_eq!(apri(&zip, "sbagliata!", None).unwrap_err().to_string(), t("Password sbagliata."));
            let (fuori, n) = apri(&zip, PW, None).unwrap();
            assert!(fuori.join("vuota/dentro").is_dir());
            assert_eq!((n, crate::base::nome(&fuori).as_str()), (2, "Segreti (2)"));
            assert_eq!(fs::read(fuori.join("sotto/due è.txt")).unwrap().len(), 150_000);
            assert_eq!(fs::read_to_string(fuori.join("uno.txt")).unwrap(), "ciao segreto");
            // nessun provvisorio rimasto
            assert_eq!(p.nomi(Some(&p.d)).iter().filter(|x| !x.contains('/')).count(), p.nomi(Some(&p.d)).iter().filter(|x| !x.contains('/') && x.starts_with("Segreti")).count());
        }
    }

    #[test]
    fn la_cartella_va_nel_cestino_solo_dopo() {
        let p = Prova::nuova();
        let c = cartella(&p);
        let ferma = Ferma::nuovo();
        ferma.ferma();
        assert!(proteggi(&c, PW, false, true, Some(&ferma)).is_err());
        assert!(c.is_dir() && !p.d.join("Segreti.zip").exists());
        proteggi(&c, PW, false, true, None).unwrap();
        assert!(!c.exists() && p.d.join("Segreti.zip").is_file());
    }

    #[test]
    fn password_deboli_e_cartelle_impossibili() {
        let p = Prova::nuova();
        assert!(password_buona("corta", "corta").is_err());
        assert!(password_buona("abbastanza", "abbastanzo").is_err());
        assert!(password_buona("abbastanza", "abbastanza").is_ok());
        assert!(proteggi(&p.d.join("manca"), PW, false, false, None).is_err());
        assert!(proteggi(Path::new(if cfg!(windows) { "C:\\" } else { "/" }), PW, false, false, None).is_err());
        let c = cartella(&p);
        let (normale, _) = archivi::comprimi(&c, None).unwrap();
        assert_eq!(apri(&normale, PW, None).unwrap_err().to_string(), t("questo archivio non ha password: aprilo da Archivi"));
    }
}
