// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I collaudi lavorano su un piccolo disco NTFS costruito in memoria. Quello «dal vero» usa
//! un'immagine fatta da Linux (`prove/crea_immagine.sh`) e confronta ogni file byte per byte.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::ntfs::{self, Dati, Pezzo, Sorgente, Volume};
use super::scansione::dal_cestino;
use super::{Cancellato, Giudizio, Scelte, Stato, cerca, estrai, salva, salva_tutti, volume};
use crate::base::Ferma;
use crate::prova::Prova;

use super::disco_finto::{CARTELLA, CLUSTER, Disco, IN_USO, MFT, attributo, fuori, modificato, nome};

impl Disco {
    fn apri(self) -> Volume {
        Volume::apri(Arc::new(self.0)).unwrap()
    }
}

fn trovati(v: &Volume, assaggia: bool) -> Vec<Cancellato> {
    cerca(v, Scelte { assaggia }, None, None).unwrap().file
}

fn quello<'a>(v: &'a [Cancellato], nome: &str) -> &'a Cancellato {
    v.iter().find(|c| c.nome == nome).unwrap_or_else(|| panic!("manca {nome}: {:?}", v.iter().map(|c| &c.nome).collect::<Vec<_>>()))
}

/// Byte diversi dappertutto, sempre gli stessi.
fn finti(n: usize, seme: u32) -> Vec<u8> {
    let mut x = seme | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

#[test]
fn nomi_cartelle_e_contenuto_tornano() {
    let p = Prova::nuova();
    let mut d = Disco::nuovo();
    // cartella viva, cartella cancellata (la sequenza e' salita di uno), cartella passata ad altri
    d.registro(30, 3, IN_USO | CARTELLA, 0, &[nome("Foto", 5, 5, 1)]);
    d.registro(31, 5, CARTELLA, 0, &[nome("Estate", 30, 3, 1)]);
    d.registro(32, 9, IN_USO | CARTELLA, 0, &[nome("Altra", 5, 5, 1)]);
    let mut foto = b"\xff\xd8\xff\xe0".to_vec();
    foto.extend(finti(9000, 1));
    d.scrivi(100, &foto[..8192]);
    d.scrivi(50, &foto[8192..]);
    d.registro(40, 2, 0, 0, &[modificato(20_000), nome("MARE~1.JPG", 31, 4, 2), nome("mare grande.jpg", 31, 4, 1), fuori(0, &[(Some(100), 2), (Some(50), 1)], 9004, 9004, 0)]);
    d.registro(41, 2, 0, 0, &[nome("nota.txt", 32, 2, 1), attributo(0x80, "altro", b"flusso"), attributo(0x80, "", b"ciao")]);
    d.registro(42, 2, IN_USO, 0, &[nome("vivo.txt", 5, 5, 1), attributo(0x80, "", b"ci sono")]);
    let v = d.apri();
    let t = trovati(&v, true);
    assert_eq!(t.len(), 2, "{t:?}");
    let f = quello(&t, "mare grande.jpg");
    assert_eq!((f.cartella.as_str(), f.cartella_certa, f.stato, f.byte, f.modificato), ("Foto\\Estate", true, Stato::Intero, 9004, Some(20_000 * 86400)));
    let s = salva(&v, f, &p.d, true, None).unwrap();
    assert_eq!(s.dove, p.d.join("Foto").join("Estate").join("mare grande.jpg"));
    assert_eq!((std::fs::read(&s.dove).unwrap() == foto, s.giudizio, s.illeggibili), (true, Giudizio::Rovinato, 0));
    // (dentro c'e' roba a caso: comincia da foto ma non si apre, e va detto)
    // la cartella non e' piu' quella: il percorso e' dichiarato incerto, il contenuto c'e'
    let n = quello(&t, "nota.txt");
    assert_eq!((n.cartella.as_str(), n.cartella_certa, n.dati.clone()), ("", false, Dati::Dentro(b"ciao".to_vec())));
    // due volte: mai sopra a quello di prima
    let s = salva(&v, n, &p.d, false, None).unwrap();
    let s2 = salva(&v, n, &p.d, false, None).unwrap();
    assert_eq!((crate::base::nome(&s.dove), crate::base::nome(&s2.dove)), ("nota.txt".into(), "nota (2).txt".into()));
}

#[test]
fn quanto_resta_di_ogni_file() {
    let _p = Prova::nuova();
    let mut d = Disco::nuovo();
    let file = |giorno: u64, nome_: &str, da: i64, n: u8| {
        vec![modificato(giorno), nome(nome_, 5, 5, 1), fuori(0, &[(Some(da), n)], u64::from(n) * 4096, u64::from(n) * 4096, 0)]
    };
    for (i, (g, n, da, q)) in
        [(1, "meta.dat", 100, 4), (1, "perso.dat", 110, 2), (1, "vecchio.dat", 120, 4), (2, "nuovo.dat", 122, 1), (1, "vuoto.dat", 130, 1), (1, "falso.png", 140, 1)]
            .into_iter()
            .enumerate()
    {
        d.registro(40 + i, 2, 0, 0, &file(g, n, da, q));
        if n != "vuoto.dat" {
            d.scrivi(da as usize, &finti(usize::from(q) * 4096, 9));
        }
    }
    // fuori dal disco: non si puo' recuperare, e non si legge
    d.registro(50, 2, 0, 0, &file(1, "oltre.dat", 5000, 1));
    d.occupa(102, 1);
    d.occupa(110, 2);
    let v = d.apri();
    let t = trovati(&v, true);
    let stato = |n: &str| quello(&t, n).stato;
    assert_eq!(stato("meta.dat"), Stato::Parziale(75));
    assert_eq!(stato("perso.dat"), Stato::Perso);
    assert_eq!((stato("vecchio.dat"), stato("nuovo.dat")), (Stato::Incerto, Stato::Intero));
    assert_eq!(stato("vuoto.dat"), Stato::Svuotato);
    assert_eq!(stato("falso.png"), Stato::Incerto);
    assert_eq!(stato("oltre.dat"), Stato::Perso);
    // i migliori per primi
    assert!(t.windows(2).all(|x| x[0].stato <= x[1].stato));
    // senza assaggio non si legge il contenuto
    assert_eq!(quello(&trovati(&v, false), "vuoto.dat").stato, Stato::Intero);
}

#[test]
fn dal_cestino_tornano_nome_e_cartella() {
    let _p = Prova::nuova();
    let prima = |s: &str| {
        let mut b = 2u64.to_le_bytes().to_vec();
        b.extend([0; 16]);
        b.extend((s.encode_utf16().count() as u32 + 1).to_le_bytes());
        b.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        b
    };
    assert_eq!(dal_cestino(&prima("C:\\Casa\\a.txt")).as_deref(), Some("Casa\\a.txt"));
    assert_eq!(dal_cestino(b"\x02\0\0\0\0\0\0\0corto"), None);
    let mut d = Disco::nuovo();
    d.registro(30, 1, IN_USO | CARTELLA, 0, &[nome("$Recycle.Bin", 5, 5, 1)]);
    d.registro(40, 2, 0, 0, &[nome("$IAB12CD.txt", 30, 1, 1), attributo(0x80, "", &prima("C:\\Casa\\conti.txt"))]);
    d.registro(41, 2, 0, 0, &[nome("$RAB12CD.txt", 30, 1, 1), attributo(0x80, "", b"conti")]);
    // una cartella intera buttata: i file dentro tengono il loro nome
    d.registro(42, 2, 0, 0, &[nome("$IZZ99ZZ", 30, 1, 1), attributo(0x80, "", &prima("C:\\Casa\\Vecchi"))]);
    d.registro(43, 2, CARTELLA, 0, &[nome("$RZZ99ZZ", 30, 1, 1)]);
    d.registro(44, 2, 0, 0, &[nome("dentro.txt", 43, 1, 1), attributo(0x80, "", b"x")]);
    let t = trovati(&d.apri(), false);
    assert_eq!(quello(&t, "conti.txt").cartella, "Casa");
    assert_eq!((quello(&t, "dentro.txt").cartella.as_str(), quello(&t, "dentro.txt").cartella_certa), ("Casa\\Vecchi", true));
}

#[test]
fn file_a_pezzi_in_piu_registrazioni_compressi_e_con_la_coda_mai_scritta() {
    let p = Prova::nuova();
    let mut d = Disco::nuovo();
    let intero = finti(3 * 4096, 3);
    d.scrivi(100, &intero[..4096]);
    d.scrivi(200, &intero[4096..]);
    // base (sequenza gia' aumentata) con l'elenco, i pezzi in due continuazioni
    d.registro(40, 4, 0, 0, &[attributo(0x20, "", &[0; 8]), nome("grande.bin", 5, 5, 1)]);
    d.registro(41, 2, 0, 40 | 3 << 48, &[fuori(1, &[(Some(200), 2)], 0, 0, 0)]);
    d.registro(42, 2, 0, 40 | 3 << 48, &[fuori(0, &[(Some(100), 1)], 12_288, 12_288, 0)]);
    // una continuazione di un file che non c'entra
    d.registro(43, 2, 0, 40 | 9 << 48, &[fuori(3, &[(Some(300), 1)], 0, 0, 0)]);
    // scritti davvero 5000 byte su 8192: il resto sul disco e' roba di altri
    d.scrivi(150, &finti(8192, 5));
    d.registro(44, 2, 0, 0, &[nome("coda.bin", 5, 5, 1), fuori(0, &[(Some(150), 2)], 8192, 5000, 0)]);
    // compresso: 1 cluster pieno su 16, poi un'unita' vuota e una non compressa
    // «abc» + copia di 4093 byte da 3 indietro (un solo gettone puo' arrivare a 4098)
    let gettone = (2u16 << 12) | (4093 - 3);
    let mut blocco = vec![0b1000, b'a', b'b', b'c'];
    blocco.extend(gettone.to_le_bytes());
    let mut c = (0xb000u16 | (blocco.len() as u16 - 1)).to_le_bytes().to_vec();
    c.extend(&blocco);
    d.scrivi(170, &c);
    let pieno = finti(16 * 4096, 8);
    d.scrivi(250, &pieno);
    d.registro(45, 2, 0, 0, &[nome("compresso.txt", 5, 5, 1), fuori(0, &[(Some(170), 1), (None, 15), (None, 16), (Some(250), 16)], 48 * 4096, 48 * 4096, 4)]);
    let v = d.apri();
    let t = trovati(&v, false);
    let contenuto = |n: &str| std::fs::read(salva(&v, quello(&t, n), &p.d, false, None).unwrap().dove).unwrap();
    assert!(contenuto("grande.bin") == intero);
    let coda = contenuto("coda.bin");
    assert!(coda[..5000] == finti(8192, 5)[..5000] && coda[5000..].iter().all(|b| *b == 0) && coda.len() == 8192);
    let c = contenuto("compresso.txt");
    assert_eq!(c.len(), 48 * 4096);
    assert!(c[..4096].iter().zip(b"abc".iter().cycle()).all(|(a, b)| a == b));
    assert!(c[4096..32 * 4096].iter().all(|b| *b == 0) && c[32 * 4096..] == pieno);
}

#[test]
fn le_strutture_rotte_non_fanno_cadere_niente() {
    let _p = Prova::nuova();
    assert_eq!(ntfs::pezzi(&[0x11, 5, 10, 0x11, 3, 0xfe, 0]), Some(vec![Pezzo { lcn: Some(10), n: 5 }, Pezzo { lcn: Some(8), n: 3 }]));
    // negativo, lungo zero, troncato, senza fine
    for b in [&[0x11, 5, 0xf0, 0][..], &[0x11, 0, 1, 0], &[0x44, 1, 1], &[0x11, 5, 10], &[0x99, 1]] {
        assert_eq!(ntfs::pezzi(b), None, "{b:?}");
    }
    assert!(Volume::apri(Arc::new(vec![0u8; 4096])).is_err());
    assert!(Volume::apri(Arc::new(Vec::new())).is_err());
    let buono = {
        let mut d = Disco::nuovo();
        d.registro(30, 1, CARTELLA, 0, &[nome("giro", 30, 1, 1)]); // figlia di se stessa
        d.registro(40, 2, 0, 0, &[modificato(1), nome("a.bin", 30, 1, 1), fuori(0, &[(Some(100), 3)], 12_000, 12_000, 4)]);
        d.registro(41, 2, 0, 0, &[attributo(0x20, "", &[0; 32]), nome("b.bin", 5, 5, 1)]);
        d.0
    };
    assert!(!trovati(&Volume::apri(Arc::new(buono.clone())).unwrap(), true).is_empty());
    // migliaia di dischi con byte a caso nella MFT e nel settore di avvio
    let caso = finti(60_000, 77);
    for giro in caso.as_chunks::<20>().0 {
        let mut d = buono.clone();
        for (k, q) in giro.as_chunks::<4>().0.iter().enumerate() {
            let x = u32::from_le_bytes(*q) as usize;
            let dove = if k == 0 { 11 + x % 54 } else { MFT * CLUSTER + [0, 6, 30, 40, 41][x % 5] * 1024 + (x >> 8) % 400 };
            if k > 0 || x.is_multiple_of(4) {
                d[dove] = (x >> 24) as u8;
            }
        }
        if let Ok(v) = Volume::apri(Arc::new(d)) {
            let _ = cerca(&v, Scelte { assaggia: true }, None, None);
        }
    }
    for b in caso.as_chunks::<50>().0 {
        let _ = ntfs::scompatta(b, 8192);
    }
}

#[test]
fn cartella_dei_cancellati_briciole_e_inizi() {
    let p = Prova::nuova();
    let mut d = Disco::nuovo();
    d.registro(11, 11, IN_USO | CARTELLA, 0, &[nome("$Extend", 5, 5, 1)]);
    d.registro(30, 1, IN_USO | CARTELLA, 0, &[nome("$Deleted", 11, 11, 1)]);
    d.registro(31, 2, CARTELLA, 0, &[nome("000B0000", 30, 1, 1)]);
    d.registro(32, 2, CARTELLA, 0, &[nome("img", 31, 1, 1)]);
    d.registro(40, 2, 0, 0, &[modificato(20_005), nome("f", 31, 1, 1), attributo(0x80, "", b"x")]);
    d.registro(41, 2, 0, 0, &[modificato(20_000), nome("nota.txt", 32, 1, 1), attributo(0x80, "", b"un testo vero e proprio")]);
    d.scrivi(100, &finti(4096, 9));
    d.registro(42, 2, 0, 0, &[modificato(20_000), nome("i.tif", 5, 5, 1), fuori(0, &[(Some(100), 1)], 3334, 3334, 0)]);
    let v = d.apri();
    let passi = std::sync::Mutex::new(Vec::new());
    let t = cerca(&v, Scelte { assaggia: true }, None, Some(&|a, b| passi.lock().unwrap().push((a, b)))).unwrap().file;
    // l'ultimo giro si vede: prima la barra restava ferma alla fine della lettura
    assert_eq!(passi.lock().unwrap().last(), Some(&(0, 1)));
    assert_eq!(t.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["nota.txt", "f", "i.tif"]);
    assert_eq!(quello(&t, "f").cartella_mostrata(), crate::lingua::t("cartella sconosciuta"));
    assert_eq!(quello(&t, "nota.txt").cartella_mostrata(), "...\\img");
    let tif = quello(&t, "i.tif");
    assert_eq!(tif.stato, Stato::Incerto);
    assert_eq!(salva(&v, tif, &p.d, false, None).unwrap().giudizio, Giudizio::Rovinato);
    let s = |n: &str, b: &[u8]| super::scansione::inizio_giusto(n, b);
    assert_eq!(s("a.TIF", b"II*\0\x08\0\0\0"), Some(true));
    assert_eq!(s("a.txt", "perché\r\n\tsì".as_bytes()), Some(true));
    assert_eq!(s("a.txt", b"c\0i\0a\0o\0"), Some(true));
    assert_eq!(s("a.txt", &finti(600, 5)), Some(false));
    assert_eq!(s("a.boh", b"boh"), None);
}

/// Un `$DATA` fuori dalla MFT con lo spazio occupato che dice lui.
fn occupa(mut a: Vec<u8>, dove: usize, n: u64) -> Vec<u8> {
    a[dove..dove + 8].copy_from_slice(&n.to_le_bytes());
    a
}

#[test]
fn disco_veloce_pesa_file_collegamenti_e_cartelle() {
    let mut d = Disco::nuovo();
    let vivo = |cartella: bool| IN_USO | if cartella { CARTELLA } else { 0 };
    let dir = |d: &mut Disco, n: usize, testo: &str, padre: u64| d.registro(n, 1, vivo(true), 0, &[nome(testo, padre, 1, 1)]);
    dir(&mut d, 30, "Foto", 5);
    dir(&mut d, 31, "Estate", 30);
    // due nomi per lo stesso file: si conta una volta; il nome corto del DOS non si vede
    let grande = || occupa(fuori(0, &[(Some(100), 2)], 5000, 5000, 0), 40, 8192);
    d.registro(40, 1, vivo(false), 0, &[nome("MAREGR~1.JPG", 31, 1, 2), nome("mare grande.jpg", 31, 1, 1), nome("copia.jpg", 30, 1, 1), grande()]);
    // dentro la MFT: a otto byte per volta; i flussi con un nome non contano
    d.registro(41, 1, vivo(false), 0, &[nome("nota.txt", 5, 5, 1), attributo(0x80, "", b"ciao"), attributo(0x80, "altro", &[1; 90])]);
    // compresso da NTFS: lo spazio vero sta nel campo in piu'
    d.registro(42, 1, vivo(false), 0, &[nome("z.log", 5, 5, 1), occupa(occupa(fuori(0, &[(Some(110), 1)], 60_000, 60_000, 4), 40, 65536), 64, 4096)]);
    // compresso da Windows: il contenuto sta in un flusso suo
    d.registro(43, 1, vivo(false), 0, &[nome("w.dll", 5, 5, 1), attributo(0x80, "WofCompressedData", &[1; 160])]);
    // giunzione: lo spazio sta altrove; segnaposto di una nuvola: e' un file come gli altri
    dir(&mut d, 33, "Dentro", 32);
    d.registro(32, 1, vivo(true), 0, &[nome("Giunzione", 5, 5, 1), attributo(0xC0, "", &0xA000_0003u32.to_le_bytes())]);
    d.registro(44, 1, vivo(false), 0, &[nome("nuvola.doc", 5, 5, 1), attributo(0x80, "", b"12345678"), attributo(0xC0, "", &0x9000_001Au32.to_le_bytes())]);
    // il contenuto in un'altra registrazione: si somma, ma solo se e' davvero la sua
    d.registro(45, 3, vivo(false), 0, &[nome("pezzi.bin", 31, 1, 1), attributo(0x20, "", &[0; 8])]);
    d.registro(46, 1, vivo(false), 45 | 3 << 48, &[grande()]);
    d.registro(47, 1, vivo(false), 45 | 2 << 48, &[grande()]);
    d.registro(48, 1, vivo(false), 45 | 3 << 48, &[occupa(fuori(2, &[(Some(120), 1)], 0, 0, 0), 40, 999)]);
    // cancellati, cartelle che girano in tondo, file di servizio
    d.registro(50, 2, 0, 0, &[nome("via.txt", 5, 5, 1), attributo(0x80, "", b"via")]);
    dir(&mut d, 51, "A", 52);
    dir(&mut d, 52, "B", 51);
    let a = super::albero(&d.apri(), Path::new("C:\\"), true, None, None).unwrap();
    let peso = |nomi: &[&str]| {
        let i = a.trova(&nomi.iter().fold(PathBuf::from("C:\\"), |p, n| p.join(n)));
        i.and_then(|i| a.nodo(i)).map(|n| (n.byte, n.file))
    };
    assert_eq!(peso(&["Foto", "Estate", "mare grande.jpg"]), Some((8192, 1)));
    assert_eq!(peso(&["Foto", "Estate", "pezzi.bin"]), Some((8192, 1)));
    assert_eq!(peso(&["Foto"]), Some((16384, 2)));
    assert_eq!(peso(&["nota.txt"]), Some((8, 1)));
    assert_eq!(peso(&["z.log"]), Some((4096, 1)));
    assert_eq!(peso(&["w.dll"]), Some((160, 1)));
    assert_eq!(peso(&["nuvola.doc"]), Some((8, 1)));
    assert_eq!((peso(&["Giunzione"]), peso(&["Foto", "copia.jpg"]), peso(&["via.txt"]), peso(&["$Bitmap"])), (None, None, None, None));
    assert_eq!(peso(&[]), Some((16384 + 8 + 4096 + 160 + 8, 6)));
}

#[test]
fn disco_veloce_si_ferma_e_rifiuta_un_disco_che_non_si_legge() {
    let ferma = Ferma::nuovo();
    ferma.ferma();
    let d = Disco::nuovo();
    let inizio = (MFT * CLUSTER + 60 * 1024) as u64;
    let rotto = Volume::apri(Arc::new(Guasto(d.0.clone(), inizio..inizio + 1))).unwrap();
    assert!(matches!(super::albero(&d.apri(), Path::new("C:\\"), true, Some(&ferma), None), Err(crate::Errore::Annullato)));
    assert!(super::albero(&rotto, Path::new("C:\\"), true, None, None).is_err());
    let intero = |s: &str| super::disco_intero(Path::new(s));
    assert_eq!([intero("c:\\"), intero("D:"), intero(r"\\?\E:\")], [Some('C'), Some('D'), Some('E')]);
    assert_eq!([intero("C:\\Windows"), intero("/"), intero(""), intero("CC:")], [None; 4]);
}

#[test]
fn i_nomi_del_disco_non_escono_dalla_cartella_scelta() {
    let _p = Prova::nuova();
    let c = |cartella: &str, nome: &str| Cancellato {
        numero: 1,
        nome: nome.into(),
        cartella: cartella.into(),
        cartella_certa: true,
        byte: 1,
        modificato: None,
        stato: Stato::Intero,
        dati: Dati::Dentro(vec![1]),
    };
    let dest = Path::new("fuori");
    let dove = |a: &str, b: &str| estrai::percorso(&c(a, b), dest, true);
    let unito = |x: &[&str]| x.iter().fold(dest.to_path_buf(), |p, n| p.join(n));
    assert_eq!(dove("..\\..\\Windows", "..\\..\\x.dll"), unito(&["_", "_", "Windows", ".._.._x.dll"]));
    assert_eq!(dove("a\\\\b:c", "con.txt"), unito(&["a", "b_c", "_con.txt"]));
    assert_eq!(dove("", "fine. "), unito(&["fine"]));
    assert_eq!(dove("", "a\u{202e}b\nc"), unito(&["a_b_c"]));
}

#[test]
fn errori_spazio_cifrati_e_fermata() {
    let p = Prova::nuova();
    let mut d = Disco::nuovo();
    let mut cifrato = fuori(0, &[(Some(100), 1)], 4096, 4096, 0);
    cifrato[13] = 0x40;
    d.registro(40, 2, 0, 0, &[nome("segreto.txt", 5, 5, 1), cifrato]);
    // dice di essere enorme ma ha un cluster solo
    d.registro(41, 2, 0, 0, &[nome("enorme.bin", 5, 5, 1), fuori(0, &[(Some(101), 1)], 1 << 50, 1 << 50, 0)]);
    d.registro(42, 2, 0, 0, &[nome("buono.txt", 5, 5, 1), attributo(0x80, "", b"ok")]);
    let v = d.apri();
    let t = trovati(&v, false);
    let mut errori = Vec::new();
    let fatti = salva_tutti(&v, &t, &p.d, false, &mut errori, None, None);
    assert_eq!((fatti.len(), errori.len()), (1, 2), "{errori:?}");
    assert_eq!(p.nomi(None), vec!["buono.txt"]);
    p.innesta("archivi.spazio_libero", 10u64);
    assert!(salva(&v, quello(&t, "buono.txt"), &p.d, false, None).unwrap_err().to_string().contains("spazio"));
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(matches!(cerca(&v, Scelte::default(), Some(&ferma), None), Err(crate::Errore::Annullato)));
}

/// Un disco con settori che non si leggono: il resto esce lo stesso.
struct Guasto(Vec<u8>, std::ops::Range<u64>);

impl Sorgente for Guasto {
    fn leggi(&self, da: u64, buf: &mut [u8]) -> std::io::Result<()> {
        if da < self.1.end && da + buf.len() as u64 > self.1.start {
            return Err(std::io::Error::other("settore rovinato"));
        }
        self.0.leggi(da, buf)
    }
}

#[test]
fn un_disco_che_si_sta_rompendo() {
    let p = Prova::nuova();
    let mut d = Disco::nuovo();
    let b = finti(4 * 4096, 4);
    d.scrivi(100, &b);
    d.registro(40, 2, 0, 0, &[nome("a.bin", 5, 5, 1), fuori(0, &[(Some(100), 4)], 4 * 4096, 4 * 4096, 0)]);
    // guasti: un cluster del file e un pezzo di MFT senza file
    let v = Volume::apri(Arc::new(Guasto(d.0.clone(), 101 * 4096..101 * 4096 + 1))).unwrap();
    let t = trovati(&v, false);
    let s = salva(&v, &t[0], &p.d, false, None).unwrap();
    let letto = std::fs::read(&s.dove).unwrap();
    assert_eq!(s.illeggibili, 4096);
    assert!(letto[..4096] == b[..4096] && letto[4096..8192].iter().all(|x| *x == 0) && letto[8192..] == b[8192..]);
    let inizio = (MFT * CLUSTER + 60 * 1024) as u64;
    let v = Volume::apri(Arc::new(Guasto(d.0, inizio..inizio + 1))).unwrap();
    let t = cerca(&v, Scelte::default(), None, None).unwrap();
    assert_eq!((t.file.len(), t.illeggibili), (1, 4096));
}

#[test]
fn mai_sul_disco_di_partenza() {
    let p = Prova::nuova();
    #[cfg(windows)]
    {
        let lettera = p.d.to_string_lossy().trim_start_matches(r"\\?\").chars().next().unwrap();
        assert!(volume::destinazione_vietata(lettera, &p.d));
        assert!(volume::destinazione_vietata(lettera, &p.d.join("non").join("ancora")));
        let tutte = volume::unita();
        assert!(tutte.iter().any(|u| u.lettera == lettera.to_ascii_uppercase() && u.byte > 0), "{tutte:?}");
    }
    // un disco che non si sa leggere conta come lo stesso
    assert!(volume::destinazione_vietata('?', &p.d));
    // la copia da amministratore rifiuta richieste storte e chi non e' questo programma
    for (l, pid) in [("", "1"), ("CC", "1"), ("1", "1"), ("C", "x"), ("C", "0"), ("C", "4")] {
        assert!(volume::passa_volume(l, pid) % 4 != 0, "{l} {pid}");
    }
}

/// `ORGANIZER_PROVA_NTFS=<cartella> cargo test ... dal_vero_ntfs -- --ignored --nocapture`
#[test]
#[ignore = "serve l'immagine di prove/crea_immagine.sh"]
fn dal_vero_ntfs() {
    let Some(base) = crate::ambiente::variabile_piena("ORGANIZER_PROVA_NTFS").map(PathBuf::from) else { panic!("ORGANIZER_PROVA_NTFS") };
    let p = Prova::nuova();
    let v = super::apri_immagine(&base.join("ntfs.img")).unwrap();
    let via = std::time::Instant::now();
    let t = trovati(&v, true);
    println!("{} file in {:?}", t.len(), via.elapsed());
    let mut errori = Vec::new();
    salva_tutti(&v, &t, &p.d, true, &mut errori, None, None);
    assert!(errori.is_empty(), "{errori:?}");
    let (mut uguali, mut male) = (0, Vec::new());
    for vero in crate::sicuro::tutti(&base.join("veri"), true, None).filter(|x| x.is_file()) {
        let rel = vero.strip_prefix(base.join("veri")).unwrap();
        let mio = [p.d.join(rel), p.d.join("compressi").join(rel)].into_iter().find(|x| x.is_file());
        if mio.is_some_and(|m| std::fs::read(m).unwrap() == std::fs::read(&vero).unwrap()) { uguali += 1 } else { male.push(rel.to_path_buf()) }
    }
    println!("{uguali} file identici");
    for c in &t {
        if let Dati::Fuori(f) = &c.dati && (f.unita > 0 || f.pezzi.len() > 1) {
            println!("{}: {} pezzi, unita' {}", c.nome, f.pezzi.len(), f.unita);
        }
    }
    assert!(male.is_empty(), "{male:?}");
}
