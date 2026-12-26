// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quanto renderebbe comprimere i giochi, tenuto a mente: guardarne uno legge tutta la sua cartella, e finche' il gioco
//! resta com'e' la risposta e' la stessa. Vale per la finestra e per il telefono.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::comprimi::{self, Analisi, Esame};
use super::{Gioco, Stato, compressi};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::{ambiente, condiviso, tf};

/// Da alzare quando cambia cosa si comprime, o quando conviene: le risposte di prima non valgono piu'.
const REGOLE: u32 = 1;
/// Un gioco cambiato meno di un cinquantesimo e' sempre lui: tanti scrivono salvataggi e registri nella loro cartella.
const POCO: u64 = 50;
/// Lo spazio guadagnato invece non si muove da solo: comprimere conviene gia' da un centesimo, e si deve vedere.
const POCHISSIMO: u64 = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Voce {
    regole: u32,
    /// quanto pesava la cartella: quello che dice il negozio non conta le mod, e vale gia' a meta' scarico
    byte: u64,
    analisi: Analisi,
}

type Voci = BTreeMap<String, Voce>;

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_analizzati.json")
}

/// Quello che non si legge si rifa': qui non c'e' niente che l'utente abbia scritto.
fn carica() -> Voci {
    std::fs::read_to_string(file()).ok().and_then(|x| serde_json::from_str(&x).ok()).unwrap_or_default()
}

/// Se non si riesce a scrivere, la prossima volta si riguarda il gioco e basta.
fn modifica(cambia: impl FnOnce(&mut Voci)) {
    let f = file();
    let _ = condiviso::sotto_lucchetto(&f, || {
        let mut v = carica();
        let prima = v.clone();
        cambia(&mut v);
        if v != prima
            && let Ok(testo) = serde_json::to_string_pretty(&v)
        {
            let _ = condiviso::scrivi(&f, &testo);
        }
    });
}

/// Dagli elenchi delle cartelle, senza aprire i file. `None` = fermato a meta'.
fn peso(cartella: &Path, ferma: &Ferma) -> Option<u64> {
    let mut tot = 0u64;
    for passo in crate::sicuro::cammina(cartella, false, None) {
        if ferma.richiesto() {
            return None;
        }
        let voci = std::fs::read_dir(&passo.cartella).into_iter().flatten().flatten();
        tot += voci.filter_map(|x| x.metadata().ok()).filter(std::fs::Metadata::is_file).map(|m| m.len()).sum::<u64>();
    }
    Some(tot)
}

/// Mentre si scarica la cartella non e' ancora il gioco; in una mista c'e' anche altro.
fn suo(g: &Gioco) -> bool {
    !g.mista && !matches!(g.stato, Stato::InScarico | Stato::Manca)
}

/// La risposta di prima, se il gioco e' ancora quello: `g` con lo spazio gia' contato ([`super::completa`]).
pub fn di(g: &Gioco, ferma: &Ferma) -> Option<Analisi> {
    let liberati = g.liberati.filter(|_| suo(g))?;
    let v = carica().remove(&compressi::di(g)).filter(|v| v.regole == REGOLE)?;
    let uguale = liberati.abs_diff(v.analisi.liberati) <= v.byte / POCHISSIMO && peso(&g.cartella, ferma)?.abs_diff(v.byte) <= v.byte / POCO;
    uguale.then_some(Analisi { liberati, ..v.analisi })
}

/// Un «non si puo'» passa (il gioco era aperto): non si tiene a mente.
pub fn ricorda(g: &Gioco, a: &Analisi, ferma: &Ferma) {
    let peso = if suo(g) && a.no.is_none() { peso(&g.cartella, ferma) } else { None };
    let Some(byte) = peso else { return dimentica(&g.cartella) };
    modifica(|v| _ = v.insert(compressi::di(g), Voce { regole: REGOLE, byte, analisi: a.clone() }));
}

/// Compresso, o tolta la compressione: il peso e' quello di prima.
pub fn aggiorna(cartella: &Path, a: &Analisi) {
    modifica(|v| _ = v.get_mut(&super::chiave(cartella)).map(|x| x.analisi = a.clone()));
}

pub fn dimentica(cartella: &Path) {
    modifica(|v| _ = v.remove(&super::chiave(cartella)));
}

/// Guarda tutti questi giochi, una volta per cartella, senza cambiare niente. Quelli rimasti uguali non si rileggono: il
/// numero dice quanti. Fermata, torna quelli gia' fatti.
pub fn analizza(giochi: &[Gioco], ferma: &Ferma, avanza: &dyn Fn(usize, usize)) -> (Vec<(PathBuf, Analisi)>, usize) {
    // dall'elenco puo' essere passata un'ora: i negozi si richiedono adesso
    let ora = super::trova().giochi;
    let (mut out, mut di_prima): (Vec<(PathBuf, Analisi)>, usize) = (Vec::new(), 0);
    for (n, g) in giochi.iter().enumerate() {
        avanza(n, giochi.len());
        if out.iter().any(|(c, _)| *c == g.cartella) {
            continue;
        }
        let mut g = ora.iter().find(|x| x.cartella == g.cartella && !x.mista).unwrap_or(g).clone();
        super::conta_spazio(&mut g, ferma);
        if let Some(a) = di(&g, ferma) {
            di_prima += 1;
            out.push((g.cartella, a));
            continue;
        }
        let Some((c, a)) = comprimi::analizza(std::slice::from_ref(&g.cartella), ferma, &|_, _| {}).pop() else { break };
        ricorda(&g, &a, ferma);
        out.push((c, a));
    }
    (out, di_prima)
}

/// Un gioco da comprimere: i file da fare, o la risposta di prima se non conveniva.
pub enum Guardato {
    Esame(Esame),
    NonConviene(Analisi),
}

/// Come [`comprimi::esamina`], ma non rilegge un gioco che non conveniva ed e' rimasto uguale.
pub fn esamina(cartella: &Path, ferma: &Ferma) -> Esito<Guardato> {
    let mut g = super::trova().giochi.into_iter().find(|g| g.cartella == cartella && !g.mista);
    if let Some(g) = &mut g {
        super::conta_spazio(g, ferma);
        if let Some(a) = di(g, ferma).filter(|a| !a.conviene) {
            return Ok(Guardato::NonConviene(a));
        }
    }
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let e = comprimi::esamina(cartella, ferma)?;
    if let Some(g) = &g {
        ricorda(g, &Analisi::from(&e), ferma);
    }
    Ok(Guardato::Esame(e))
}

/// Perche' non si comprime un gioco che non conviene.
pub fn niente_da_fare(nome: &str, a: &Analisi) -> String {
    if a.liberati > 0 {
        return tf("«{0}» è già compresso: non c'è altro da guadagnare.", &[&nome]);
    }
    let misura = |b: u64| crate::analisi::misura(b as f64);
    tf(
        "Comprimere «{0}» non conviene: i suoi file sono già compressi per conto loro, e si libererebbero solo {1} circa su {2}.",
        &[&nome, &misura(a.risparmio), &misura(a.peso)],
    )
}

/// Quanti non si sono riguardati, per chi legge.
pub fn non_riguardati(quanti: usize) -> Option<String> {
    (quanti > 0).then(|| format!("{} {quanti}.", t("Come all'ultima analisi, quindi non riguardati:")))
}

#[cfg(all(test, windows))]
mod prove {
    use std::sync::Arc;

    use super::*;
    use crate::ambiente::Sistema;
    use crate::giochi::registro::{Finto, Ramo, Registro};
    use crate::giochi::{completa, trova};
    use crate::prova::Prova;

    /// Byte che non si comprimono, sempre gli stessi.
    fn a_caso(quanti: usize, mut x: u64) -> Vec<u8> {
        (0..quanti)
            .map(|_| {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (x >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn un_gioco_rimasto_uguale_non_si_riguarda() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        p.casa(&p.d.join("casa"));
        for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA"] {
            p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
        }
        p.innesta("spazio.unita", Vec::<crate::spazio::disco::Unita>::new());
        let reg = Arc::new(Finto::default());
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
        p.innesta("giochi.registro", reg as Arc<dyn Registro>);
        p.file(
            "Steam/steamapps/appmanifest_9999950.acf",
            "\"AppState\"\n{\n\"appid\" \"9999950\"\n\"name\" \"Caso\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Caso\"\n}\n",
        );
        let dati = "Steam/steamapps/common/Caso/dati.pak";
        p.file_byte(dati, &a_caso(1_000_000, 1));
        let ferma = Ferma::nuovo();
        let letto = || {
            let mut g = trova().giochi.remove(0);
            completa(&mut g, &ferma);
            g
        };
        let guarda = || {
            let (v, di_prima) = analizza(&[letto()], &ferma, &|_, _| {});
            (v[0].1.conviene, di_prima)
        };
        assert_eq!((di(&letto(), &ferma), guarda(), guarda()), (None, (false, 0), (false, 1)));
        assert!(matches!(esamina(&letto().cartella, &ferma), Ok(Guardato::NonConviene(_))));
        // un registro in piu' non e' un aggiornamento
        p.file_byte("Steam/steamapps/common/Caso/gioco.log", &vec![b'a'; 15_000]);
        assert_eq!(guarda(), (false, 1));
        // un aggiornamento si': adesso conviene, e la risposta nuova prende il posto della vecchia
        let righe: Vec<u8> = (0..40_000).flat_map(|i| format!("riga numero {i} di un file di gioco\r\n").into_bytes()).collect();
        p.file_byte("Steam/steamapps/common/Caso/nuovo.pak", &righe);
        assert!(di(&letto(), &ferma).is_none());
        assert!(matches!(esamina(&letto().cartella, &ferma), Ok(Guardato::Esame(e)) if e.vale_la_pena()));
        assert_eq!(guarda(), (true, 1));
        // compresso da un altro programma: il peso e' lo stesso, lo spazio no
        comprimi::comprimi(&comprimi::esamina(&letto().cartella, &ferma).unwrap(), &ferma, &|_, _| {}).unwrap();
        assert_eq!((guarda(), guarda()), ((false, 0), (false, 1)));
        assert!(niente_da_fare("Caso", &di(&letto(), &ferma).unwrap()).contains("già compresso"));
        // una memoria rovinata, o con altre regole, si rifa'
        std::fs::write(file(), "{ rotto").unwrap();
        assert_eq!((guarda(), guarda()), ((false, 0), (false, 1)));
        modifica(|v| v.values_mut().for_each(|x| x.regole += 1));
        assert_eq!(guarda(), (false, 0));
        // a meta' scarico non si tiene a mente, anche se il negozio dice gia' la grandezza finale
        let mut g = letto();
        let a = di(&g, &ferma).unwrap();
        g.stato = Stato::InScarico;
        assert!(di(&g, &ferma).is_none());
        ricorda(&g, &a, &ferma);
        assert!(di(&letto(), &ferma).is_none());
        // cresciuto senza che il negozio lo sappia (le mod)
        let g = Gioco { byte: Some(1), ..letto() };
        ricorda(&g, &a, &ferma);
        assert!(di(&g, &ferma).is_some());
        p.file_byte("Steam/steamapps/common/Caso/mod.pak", &a_caso(500_000, 2));
        assert!(di(&g, &ferma).is_none());
        ferma.ferma();
        assert_eq!(analizza(&trova().giochi, &ferma, &|_, _| {}), (Vec::new(), 0));
    }
}
