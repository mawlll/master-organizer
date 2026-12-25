// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Far partire un gioco di Battle.net. L'indirizzo `battlenet://` che il programma scrive apre solo la pagina del
//! gioco: per giocare serve il suo comando `--exec="launch CODICE"`, lo stesso che usano Playnite e bnetlauncher.

use super::client::{self, Client};
use crate::base::{Errore, Esito, Ferma};
use crate::{processo, t};

/// Un indirizzo solo nostro: lo capisce [`super::apri`].
pub(super) const LANCIA: &str = "battlenet://lancia/";

/// Come si chiama il gioco nel comando per disinstallarlo, e come in quello per farlo partire (maiuscole comprese).
const CODICI: [(&str, &str); 11] = [
    ("s1", "S1"), ("s2", "S2"), ("d3", "D3"), ("diablo3", "D3"), ("fenris", "Fen"), ("osi", "OSI"), ("hs_beta", "WTCG"), ("heroes", "Hero"),
    ("prometheus", "Pro"), ("w3", "W3"), ("wow", "WoW"),
];

/// L'indirizzo che fa partire il gioco; `None` = non se ne sa il codice, e si apre la sua pagina.
pub(super) fn avvia(id: &str) -> Option<String> {
    CODICI.iter().find(|(x, _)| x.eq_ignore_ascii_case(id)).map(|(_, codice)| format!("{LANCIA}{codice}"))
}

/// In fondo all'indirizzo di un gioco che Battle.net non sa piu' di avere.
const PERSO: &str = "?perso";

/// Come [`avvia`], per un gioco che c'e' ma che Battle.net non elenca fra gli installati (succede reinstallando lui o
/// Windows): chiedergli di farlo partire apre solo la pagina con «Installa».
pub(super) fn avvia_perso(id: &str) -> Option<String> {
    avvia(id).map(|x| x + PERSO)
}

/// Battle.net appena aperto non ascolta ancora: di solito diventa cinque o piu' pezzi, poi entra nell'account.
fn client() -> Option<Client> {
    let exe = client::programma("battlenet", "Battle.net.exe")?;
    Some(Client { exe, argomenti: "", pezzo: "Battle.net.exe", quanti: 5, poi: 5 })
}

pub(super) fn lancia(codice: &str, ferma: &Ferma) -> Esito<()> {
    if codice.ends_with(PERSO) {
        return Err(Errore::PerOra(t("Battle.net non sa più che questo gioco è installato, quindi non lo fa partire. I file ci sono ancora: apri Battle.net, vai alla pagina del gioco, scegli la voce per indicare dove è già installato e dagli la sua cartella. Poi rileggi l'elenco e riprova.")));
    }
    if !CODICI.iter().any(|(_, x)| *x == codice) {
        return Err(Errore::valore(t("Questo indirizzo non si apre da qui.")));
    }
    let Some(c) = client() else { return Err(Errore::valore(t("Il programma di questo negozio non risulta installato."))) };
    let argomenti = format!("--exec=\"launch {codice}\"");
    client::con(&c, ferma, || processo::apri_negozio(&c.exe, &argomenti, None))
}

/// Il disinstallatore di Battle.net vuole il suo programma aperto; se non si trova, si prova lo stesso.
pub(super) fn disinstalla(d: &super::Comando, ferma: &Ferma) -> Esito<()> {
    match client() {
        Some(c) => client::con(&c, ferma, || d.parti()),
        None => Ok(d.parti()?),
    }
}

#[cfg(test)]
mod prove {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::ambiente::Sistema;
    use crate::giochi::registro::{Finto, Ramo, Registro};
    use crate::giochi::tempo::ApertiFinti;
    use crate::prova::Prova;

    #[test]
    fn il_gioco_parte_e_non_si_ferma_alla_sua_pagina() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        let exe = p.file("Battle.net/Battle.net.exe", "MZ");
        let reg = Arc::new(Finto::default());
        reg.testi(Ramo::Classi, "battlenet", &[("URL Protocol", "")]);
        let come: Arc<dyn Registro> = reg.clone();
        p.innesta("giochi.registro", come);
        p.innesta("giochi.client", Duration::from_millis(5));
        let (fatti, aperti) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(5usize)));
        let (f, a, e) = (fatti.clone(), aperti.clone(), exe.clone());
        let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
            f.lock().unwrap().push(x.display().to_string());
            *a.lock().unwrap() = 5;
            Ok(())
        });
        p.innesta("processo.apri", finto);
        let a = aperti.clone();
        let finti: ApertiFinti = Arc::new(move || vec![e.clone(); *a.lock().unwrap()]);
        p.innesta("giochi.aperti", finti);
        let s2 = avvia("s2").unwrap();
        assert_eq!((s2.as_str(), avvia("FENRIS").as_deref(), avvia("d1")), ("battlenet://lancia/S2", Some("battlenet://lancia/Fen"), None));
        assert!(super::super::apri(&s2, &Ferma::nuovo()).is_err(), "Windows non dice dov'e' il programma");
        reg.testi(Ramo::Classi, r"battlenet\shell\open\command", &[("", &format!("\"{}\" --uri=\"%1\"", exe.display()))]);
        let lancio = format!("{} --exec=\"launch S2\"", exe.display());
        super::super::apri(&s2, &Ferma::nuovo()).unwrap();
        assert_eq!(*fatti.lock().unwrap(), std::slice::from_ref(&lancio));
        // solo i codici conosciuti
        assert!(super::super::apri("battlenet://lancia/S2/x", &Ferma::nuovo()).is_err() && super::super::apri("battlenet://lancia/s2", &Ferma::nuovo()).is_err());
        assert!(matches!(super::super::apri(&avvia_perso("osi").unwrap(), &Ferma::nuovo()), Err(Errore::PerOra(_))));
        assert_eq!(fatti.lock().unwrap().len(), 1, "un gioco che Battle.net non sa di avere non si chiede");
        // spento: prima si apre lui, poi il gioco
        *aperti.lock().unwrap() = 0;
        fatti.lock().unwrap().clear();
        super::super::apri(&s2, &Ferma::nuovo()).unwrap();
        assert_eq!(*fatti.lock().unwrap(), [exe.display().to_string(), lancio]);
        // fermato mentre si apre: non parte piu' niente
        *aperti.lock().unwrap() = 0;
        fatti.lock().unwrap().clear();
        let ferma = Ferma::nuovo();
        ferma.ferma();
        assert!(matches!(super::super::apri(&s2, &ferma), Err(Errore::Annullato)));
        assert_eq!(*fatti.lock().unwrap(), [exe.display().to_string()]);
        // e per disinstallare lo stesso
        *aperti.lock().unwrap() = 0;
        fatti.lock().unwrap().clear();
        let toglie = p.file("Agent/Blizzard Uninstaller.exe", "MZ");
        super::super::disinstalla(&super::super::Comando::da(&format!("\"{}\" --uid=s2", toglie.display())).unwrap(), &Ferma::nuovo()).unwrap();
        assert_eq!(*fatti.lock().unwrap(), [exe.display().to_string(), format!("{} --uid=s2", toglie.display())]);
    }
}
