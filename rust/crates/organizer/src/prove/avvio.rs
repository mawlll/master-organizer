// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dell'avvio: argomenti (-psn_ del Mac, «apri <cartella>», riga di comando).

use organizer_core::prova::Prova;

use super::*;

fn os(a: &[&str]) -> Vec<OsString> {
    a.iter().map(OsString::from).collect()
}

#[test]
fn senza_argomenti_la_finestra() {
    assert_eq!(analizza(vec![], false), Avvio::Finestra { cartella: None });
    assert_eq!(analizza(vec![], true), Avvio::Finestra { cartella: None });
}

#[test]
fn sistema_e_la_partenza_col_computer() {
    assert_eq!(analizza(os(&["--sistema"]), false), Avvio::Sistema);
    assert_eq!(analizza(os(&["--sistema"]), true), Avvio::Sistema);
}

#[test]
fn con_argomenti_la_riga_di_comando() {
    assert_eq!(
        analizza(os(&["--json", "duplicati", "contenuto", "x"]), false),
        Avvio::RigaDiComando(os(&["--json", "duplicati", "contenuto", "x"]))
    );
    // «apri» non in prima posizione non e' «apri»
    assert_eq!(analizza(os(&["analisi", "apri"]), false), Avvio::RigaDiComando(os(&["analisi", "apri"])));
}

#[test]
fn psn_del_finder_si_scarta_solo_sul_mac() {
    assert_eq!(analizza(os(&["-psn_0_123"]), true), Avvio::Finestra { cartella: None });
    assert_eq!(analizza(os(&["-psn_0_123", "analisi", "/x"]), true), Avvio::RigaDiComando(os(&["analisi", "/x"])));
    // fuori dal Mac e' un argomento come un altro
    assert_eq!(analizza(os(&["-psn_0_123"]), false), Avvio::RigaDiComando(os(&["-psn_0_123"])));
}

#[test]
fn apri_porta_la_finestra_sulla_cartella() {
    let p = Prova::nuova();
    let d = organizer_core::base::testo(&p.d);
    assert_eq!(analizza(os(&["apri", &d]), false), Avvio::Finestra { cartella: Some(p.d.clone()) });
    assert_eq!(analizza(os(&["-psn_0_1", "apri", &d]), true), Avvio::Finestra { cartella: Some(p.d.clone()) });
    // cartella che non c'e': finestra senza cartella (mai la riga di comando)
    let manca = organizer_core::base::testo(&p.d.join("non_esiste"));
    assert_eq!(analizza(os(&["apri", &manca]), false), Avvio::Finestra { cartella: None });
    assert_eq!(analizza(os(&["apri"]), false), Avvio::Finestra { cartella: None });
}

#[test]
fn apri_con_spazi_nel_nome() {
    // Esplora risorse puo' passare la cartella spezzata in piu' argomenti: si rimettono insieme
    let p = Prova::nuova();
    let cartella = p.d.join("con spazi  doppi");
    std::fs::create_dir_all(&cartella).unwrap();
    let testo = organizer_core::base::testo(&cartella);
    let (prima, dopo) = testo.split_once("con spazi").unwrap();
    let pezzi = vec![OsString::from(format!("{prima}con")), OsString::from(format!("spazi{dopo}"))];
    // " ".join dei pezzi ridà il nome intero (Python fa lo stesso)
    assert_eq!(cartella_da_argomenti(&pezzi), Some(cartella.clone()));
    assert_eq!(cartella_da_argomenti(&[OsString::from(&testo)]), Some(cartella));
}

// tests/test_revisione_d.py::TestRevisioneD (la funzione e' `menu_esplora.cartella_da_argomenti`)
#[test]
fn test_cartella_dal_menu_di_esplora() {
    let p = Prova::nuova();
    let d = organizer_core::base::testo(&p.d);
    assert_eq!(cartella_da_argomenti(&os(&[&d])), Some(p.d.clone()));
    assert_eq!(cartella_da_argomenti(&os(&[&format!("\"{d}\"")])), Some(p.d.clone()));
    assert_eq!(cartella_da_argomenti(&os(&[&organizer_core::base::testo(&p.d.join("non_esiste"))])), None);
    assert_eq!(cartella_da_argomenti(&[]), None);
    if cfg!(windows) {
        let disco = &d[..2]; // «C:»
        assert_eq!(cartella_da_argomenti(&os(&[&format!("{disco}\"")])), Some(PathBuf::from(format!("{disco}\\"))));
    }
}

/// La copia che prende il posto di un'altra non chiede di nuovo i permessi, e il suo segno non fa
/// scambiare la finestra per la riga di comando.
#[test]
fn la_copia_nuova_non_richiede_i_permessi() {
    let p = Prova::nuova();
    let mut a = os(&["analisi", GIA_CHIESTO]);
    togli_gia_chiesto(&mut a);
    assert_eq!(a, os(&["analisi", GIA_CHIESTO]), "vale solo davanti");
    assert!(da_chiedere(), "la prima volta si chiede");
    assert!(!da_chiedere(), "una volta sola");
    CHIESTO.store(false, Ordering::SeqCst);
    for (cartella, aspettato) in [(None, None), (Some(p.d.as_path()), Some(p.d.clone()))] {
        let mut a: Vec<OsString> = argomenti_admin(cartella).into_iter().map(OsString::from).collect();
        togli_gia_chiesto(&mut a);
        assert_eq!(analizza(a, false), Avvio::Finestra { cartella: aspettato });
        assert!(!da_chiedere());
    }
}
